//! Sound of the remote computer in embedded `IronRDP` sessions.
//!
//! Sound is an extra: whatever goes wrong with it, the session goes on. The
//! session therefore never talks to the sound device. Wave blocks go through a
//! bounded queue to a thread of their own (a full queue drops sound), and the
//! virtual channels sit behind a [`Shield`] that switches off a failing channel
//! instead of handing its error to the session.

// Without a way to play sound the thread behind it is only used by the tests.
#![cfg_attr(not(any(windows, feature = "system-audio")), allow(dead_code))]

use std::any::Any;
use std::borrow::Cow;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ironrdp::core::AsAny;
use ironrdp::pdu::gcc::{ChannelName, ChannelOptions};
use ironrdp::pdu::PduResult;
use ironrdp::rdpdr::{NoopRdpdrBackend, Rdpdr};
use ironrdp::rdpsnd::client::{Rdpsnd, RdpsndClientHandler};
use ironrdp::rdpsnd::pdu::{AudioFormat, AudioFormatFlags, PitchPdu, VolumePdu};
use ironrdp::svc::{CompressionCondition, SvcClientProcessor, SvcMessage, SvcProcessor};

/// Wave blocks that may wait for the sound thread (well over a second).
const QUEUE: usize = 64;

/// How long the session waits for the sound thread to pick the formats.
const FORMATS_TIMEOUT: Duration = Duration::from_millis(500);

/// Sound waiting to be played at which the device counts as stuck or missing
/// (the backend keeps two seconds at most), and at which it counts as back.
const STALLED: Duration = Duration::from_millis(1500);
const PLAYING: Duration = Duration::from_millis(500);

/// Whether this build can play sound at all.
pub const fn available() -> bool {
    cfg!(any(windows, feature = "system-audio"))
}

/// The virtual channels for sound, or `None` when it cannot be played here.
///
/// Windows servers use the sound channel only when the device redirection
/// channel is there too. It announces no drive, printer or other device.
pub(crate) fn channels(client_name: &str) -> Option<(Shield<Rdpsnd>, Shield<Rdpdr>)> {
    let handler = system_player()?;
    let clock = Instant::now();
    let sound = Rdpsnd::new(Box::new(handler)).with_clock(Box::new(move || clock.elapsed()));
    let devices = Rdpdr::new(Box::new(NoopRdpdrBackend), client_name.to_owned());
    Some((Shield::new(sound), Shield::new(devices)))
}

#[cfg(any(windows, feature = "system-audio"))]
fn system_player() -> Option<Player> {
    Player::spawn(|| Box::new(ironrdp_rdpsnd_native::cpal::RdpsndBackend::new()))
}

#[cfg(not(any(windows, feature = "system-audio")))]
fn system_player() -> Option<Player> {
    None
}

enum Job {
    Choose(Vec<AudioFormat>, SyncSender<Vec<AudioFormat>>),
    Wave(AudioFormat, u32, Vec<u8>),
    Volume(VolumePdu),
    Close,
}

/// Session side of the sound thread. The thread ends when this is dropped.
struct Player {
    jobs: SyncSender<Job>,
    /// Sound still to be played, in microseconds.
    latency: Arc<AtomicU64>,
    dropping: bool,
}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Player").finish_non_exhaustive()
    }
}

impl Player {
    /// Start the sound thread; `backend` runs on it and plays the sound.
    fn spawn(backend: fn() -> Box<dyn RdpsndClientHandler>) -> Option<Self> {
        let (jobs, queue) = sync_channel(QUEUE);
        let latency = Arc::new(AtomicU64::new(0));
        let shared = Arc::clone(&latency);
        let started = std::thread::Builder::new()
            .name("rustremote-rdp-sound".into())
            .spawn(move || play(backend().as_mut(), &queue, &shared));
        if let Err(err) = started {
            tracing::warn!("rdp sound: thread not started, no sound: {err}");
            return None;
        }
        Some(Self {
            jobs,
            latency,
            dropping: false,
        })
    }

    fn send(&mut self, job: Job) {
        match self.jobs.try_send(job) {
            Ok(()) => self.dropping = false,
            Err(TrySendError::Full(_)) => {
                if !self.dropping {
                    self.dropping = true;
                    tracing::warn!("rdp sound: playback is too slow, dropping sound");
                }
            }
            // The sound thread is gone; the session goes on in silence.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }
}

fn play(backend: &mut dyn RdpsndClientHandler, queue: &Receiver<Job>, latency: &AtomicU64) {
    let mut stalled = false;
    while let Ok(job) = queue.recv() {
        match job {
            Job::Choose(offered, reply) => {
                let _ = reply.send(backend.choose_formats(&offered));
            }
            Job::Wave(format, ts, data) => backend.wave(&format, ts, Cow::Owned(data)),
            Job::Volume(volume) => backend.set_volume(volume),
            Job::Close => backend.close(),
        }
        let left = backend.playback_latency();
        if !stalled && left > STALLED {
            stalled = true;
            tracing::warn!("rdp sound: the sound device of this computer does not play");
        } else if stalled && left < PLAYING {
            stalled = false;
            tracing::info!("rdp sound: the sound device plays again");
        }
        let micros = u64::try_from(left.as_micros()).unwrap_or(u64::MAX);
        latency.store(micros, Ordering::Relaxed);
    }
    backend.close();
}

impl RdpsndClientHandler for Player {
    fn get_flags(&self) -> AudioFormatFlags {
        AudioFormatFlags::VOLUME
    }

    fn get_formats(&self) -> &[AudioFormat] {
        &[]
    }

    fn choose_formats(&self, server_formats: &[AudioFormat]) -> Vec<AudioFormat> {
        let (reply, chosen) = sync_channel(1);
        let asked = self
            .jobs
            .try_send(Job::Choose(server_formats.to_vec(), reply))
            .is_ok();
        // No answer means no format, so the server sends no sound.
        let formats = asked
            .then(|| chosen.recv_timeout(FORMATS_TIMEOUT).ok())
            .flatten()
            .unwrap_or_default();
        if formats.is_empty() {
            tracing::warn!(
                "rdp sound: nothing playable among the {} formats of the server, no sound",
                server_formats.len()
            );
        }
        formats
    }

    fn wave(&mut self, format: &AudioFormat, ts: u32, data: Cow<'_, [u8]>) {
        self.send(Job::Wave(format.clone(), ts, data.into_owned()));
    }

    fn playback_latency(&self) -> Duration {
        Duration::from_micros(self.latency.load(Ordering::Relaxed))
    }

    fn set_volume(&mut self, volume: VolumePdu) {
        self.send(Job::Volume(volume));
    }

    fn set_pitch(&mut self, _pitch: PitchPdu) {}

    fn close(&mut self) {
        self.send(Job::Close);
    }
}

/// A virtual channel the session can do without: an error or panic in it turns
/// the channel off and is not passed on.
#[derive(Debug)]
pub(crate) struct Shield<T> {
    inner: T,
    failed: bool,
}

impl<T: SvcProcessor> Shield<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            failed: false,
        }
    }

    fn guard(
        &mut self,
        step: impl FnOnce(&mut T) -> PduResult<Vec<SvcMessage>>,
    ) -> PduResult<Vec<SvcMessage>> {
        if self.failed {
            return Ok(Vec::new());
        }
        let reason = match catch_unwind(AssertUnwindSafe(|| step(&mut self.inner))) {
            Ok(Ok(messages)) => return Ok(messages),
            Ok(Err(err)) => err.to_string(),
            Err(_) => "internal error".to_owned(),
        };
        self.failed = true;
        tracing::warn!(
            channel = ?self.inner.channel_name(),
            "rdp sound: channel turned off, the session goes on: {reason}"
        );
        Ok(Vec::new())
    }
}

impl<T: 'static> AsAny for Shield<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl<T: SvcProcessor> SvcProcessor for Shield<T> {
    fn channel_name(&self) -> ChannelName {
        self.inner.channel_name()
    }

    fn compression_condition(&self) -> CompressionCondition {
        self.inner.compression_condition()
    }

    fn channel_options(&self) -> ChannelOptions {
        self.inner.channel_options()
    }

    fn max_message_size(&self) -> Option<usize> {
        self.inner.max_message_size()
    }

    fn message_context(&self) -> Option<u64> {
        self.inner.message_context()
    }

    fn start(&mut self) -> PduResult<Vec<SvcMessage>> {
        self.guard(SvcProcessor::start)
    }

    fn process(&mut self, payload: &[u8]) -> PduResult<Vec<SvcMessage>> {
        self.guard(|inner| inner.process(payload))
    }
}

impl<T: SvcClientProcessor> SvcClientProcessor for Shield<T> {}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp::pdu::pdu_other_err;
    use ironrdp::rdpsnd::pdu::WaveFormat;
    use std::sync::Mutex;

    fn pcm() -> AudioFormat {
        AudioFormat {
            format: WaveFormat::PCM,
            n_channels: 2,
            n_samples_per_sec: 44_100,
            n_avg_bytes_per_sec: 176_400,
            n_block_align: 4,
            bits_per_sample: 16,
            data: None,
        }
    }

    fn wait_for(done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    static HEARD: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static CLOSED: AtomicU64 = AtomicU64::new(0);

    #[derive(Debug)]
    struct Recorder;

    impl RdpsndClientHandler for Recorder {
        fn get_formats(&self) -> &[AudioFormat] {
            &[]
        }
        fn choose_formats(&self, offered: &[AudioFormat]) -> Vec<AudioFormat> {
            offered.iter().take(1).cloned().collect()
        }
        fn wave(&mut self, _: &AudioFormat, _: u32, data: Cow<'_, [u8]>) {
            HEARD.lock().unwrap().extend_from_slice(&data);
        }
        fn playback_latency(&self) -> Duration {
            Duration::from_millis(40)
        }
        fn set_volume(&mut self, _: VolumePdu) {}
        fn set_pitch(&mut self, _: PitchPdu) {}
        fn close(&mut self) {
            CLOSED.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn sound_reaches_the_backend_in_order_and_stops_with_the_session() {
        let mut player = Player::spawn(|| Box::new(Recorder)).unwrap();
        assert_eq!(player.choose_formats(&[pcm(), pcm()]).len(), 1);
        for n in 0..10u8 {
            player.wave(&pcm(), 0, Cow::Owned(vec![n]));
        }
        assert!(wait_for(|| HEARD.lock().unwrap().len() == 10));
        assert_eq!(*HEARD.lock().unwrap(), (0..10).collect::<Vec<u8>>());
        assert_eq!(player.playback_latency(), Duration::from_millis(40));
        drop(player);
        assert!(wait_for(|| CLOSED.load(Ordering::Relaxed) == 1));
    }

    /// Hangs in the first call or panics, like a broken sound driver could.
    #[derive(Debug)]
    struct Broken {
        hang: bool,
    }

    impl RdpsndClientHandler for Broken {
        fn get_formats(&self) -> &[AudioFormat] {
            &[]
        }
        fn choose_formats(&self, _: &[AudioFormat]) -> Vec<AudioFormat> {
            if self.hang {
                std::thread::sleep(Duration::from_secs(20));
            }
            panic!("broken driver");
        }
        fn wave(&mut self, _: &AudioFormat, _: u32, _: Cow<'_, [u8]>) {}
        fn set_volume(&mut self, _: VolumePdu) {}
        fn set_pitch(&mut self, _: PitchPdu) {}
        fn close(&mut self) {}
    }

    #[test]
    fn a_broken_sound_driver_does_not_hold_up_the_session() {
        let backends: [fn() -> Box<dyn RdpsndClientHandler>; 2] = [
            || Box::new(Broken { hang: true }),
            || Box::new(Broken { hang: false }),
        ];
        for backend in backends {
            let start = Instant::now();
            let mut player = Player::spawn(backend).unwrap();
            assert!(player.choose_formats(&[pcm()]).is_empty());
            for _ in 0..QUEUE * 3 {
                player.wave(&pcm(), 0, Cow::Owned(vec![0; 4096]));
            }
            player.close();
            drop(player);
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    #[derive(Debug)]
    struct Failing {
        panics: bool,
        calls: usize,
    }

    ironrdp::core::impl_as_any!(Failing);

    impl SvcProcessor for Failing {
        fn channel_name(&self) -> ChannelName {
            Rdpsnd::NAME
        }
        fn process(&mut self, _: &[u8]) -> PduResult<Vec<SvcMessage>> {
            self.calls += 1;
            assert!(!self.panics, "channel bug");
            Err(pdu_other_err!("bad data"))
        }
    }

    #[test]
    fn a_failing_channel_is_turned_off_without_an_error() {
        for panics in [false, true] {
            let mut channel = Shield::new(Failing { panics, calls: 0 });
            assert_eq!(channel.channel_name(), Rdpsnd::NAME);
            for _ in 0..3 {
                assert!(channel.process(&[1, 2, 3]).unwrap().is_empty());
            }
            assert_eq!(channel.inner.calls, 1);
        }
    }

    #[test]
    fn channels_exist_only_where_sound_can_be_played() {
        assert_eq!(channels("RustRemote").is_some(), available());
    }
}
