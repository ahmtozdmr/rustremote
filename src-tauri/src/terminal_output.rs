//! Where the output of a terminal goes. The session belongs to no window: moving
//! its tab to another one only replaces the channel, and no output is lost.

use tauri::ipc::Channel;
use tokio::sync::watch;

use crate::dto::TerminalEventDto;

struct Sink {
    /// The window showing the terminal; `None` while the tab is on its way.
    channel: Option<Channel<TerminalEventDto>>,
    /// The session was closed: nobody will ask for its output any more.
    closed: bool,
}

/// Output of one terminal, sent to the window that shows it at the moment.
pub struct TerminalOutput(watch::Sender<Sink>);

impl TerminalOutput {
    /// Output for the window behind `channel`.
    pub fn new(channel: Channel<TerminalEventDto>) -> Self {
        Self(watch::Sender::new(Sink {
            channel: Some(channel),
            closed: false,
        }))
    }

    /// Pass an event on. While no window shows the terminal this waits, which also
    /// makes the server wait instead of filling the memory.
    pub async fn send(&self, event: TerminalEventDto) {
        let mut changes = self.0.subscribe();
        loop {
            {
                let sink = changes.borrow_and_update();
                let sent = sink
                    .channel
                    .as_ref()
                    .is_some_and(|channel| channel.send(event.clone()).is_ok());
                if sent || sink.closed {
                    return;
                }
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// Send nothing more to the window that shows the terminal. Its last event is
    /// [`TerminalEventDto::Held`]; everything after it goes to the next window.
    pub fn hold(&self) {
        self.0.send_modify(|sink| {
            if let Some(channel) = sink.channel.take() {
                let _ = channel.send(TerminalEventDto::Held);
            }
        });
    }

    /// The window behind `channel` shows the terminal from now on.
    pub fn attach(&self, channel: Channel<TerminalEventDto>) {
        self.0.send_modify(|sink| sink.channel = Some(channel));
    }

    /// The session ends: output nobody has taken over is dropped.
    pub fn close(&self) {
        self.0.send_modify(|sink| sink.closed = true);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tauri::ipc::{Channel, InvokeResponseBody};

    use super::TerminalOutput;
    use crate::dto::TerminalEventDto;

    type Seen = Arc<Mutex<Vec<String>>>;

    fn window() -> (Channel<TerminalEventDto>, Seen) {
        let seen = Seen::default();
        let list = Arc::clone(&seen);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                list.lock().unwrap().push(json);
            }
            Ok(())
        });
        (channel, seen)
    }

    fn exit(code: u32) -> TerminalEventDto {
        TerminalEventDto::Exit { code }
    }

    #[tokio::test]
    async fn a_new_window_gets_what_came_after_the_old_one() {
        let (first, old) = window();
        let (second, new) = window();
        let output = Arc::new(TerminalOutput::new(first));
        output.send(exit(1)).await;
        output.hold();
        let waiting = tokio::spawn({
            let output = Arc::clone(&output);
            async move {
                output.send(exit(2)).await;
                output.send(exit(3)).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished());
        output.attach(second);
        waiting.await.unwrap();
        assert_eq!(
            *old.lock().unwrap(),
            [r#"{"type":"exit","code":1}"#, r#"{"type":"held"}"#]
        );
        assert_eq!(
            *new.lock().unwrap(),
            [r#"{"type":"exit","code":2}"#, r#"{"type":"exit","code":3}"#]
        );
    }

    #[tokio::test]
    async fn a_window_that_is_gone_loses_no_event() {
        let dead = Channel::new(|_| Err(tauri::Error::WebviewNotFound));
        let (next, seen) = window();
        let output = Arc::new(TerminalOutput::new(dead));
        let waiting = tokio::spawn({
            let output = Arc::clone(&output);
            async move { output.send(exit(1)).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        output.attach(next);
        waiting.await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn closing_the_session_ends_the_wait() {
        let (channel, seen) = window();
        let output = Arc::new(TerminalOutput::new(channel));
        output.hold();
        let waiting = tokio::spawn({
            let output = Arc::clone(&output);
            async move { output.send(exit(1)).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        output.close();
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [r#"{"type":"held"}"#]);
    }
}
