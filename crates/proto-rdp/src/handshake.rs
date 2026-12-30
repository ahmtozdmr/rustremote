//! The connection sequence after the TLS upgrade, up to the first picture.
//!
//! `ironrdp_tokio::connect_finalize` gives up when a server sends anything but
//! the next message of the sequence while it opens the desktop. Windows can
//! report the sign-in first (Save Session Info), and `FreeRDP` waits on in that
//! case. This does the same, and does not wait for a silent server for ever.

use std::time::Duration;

use ironrdp::connector::credssp::{CredsspAuth, CredsspSequence};
use ironrdp::connector::{
    ClientConnector, ClientConnectorState, ConnectionOutcome, ConnectorError, ConnectorErrorExt,
    ConnectorResult, MultitransportResult, Sequence as _, ServerName, State as _,
};
use ironrdp::core::WriteBuf;
use ironrdp::pdu::mcs;
use ironrdp::pdu::rdp::headers::{self, ShareControlPdu, ShareDataPdu};
use ironrdp::pdu::rdp::multitransport::MultitransportResponsePdu;
use ironrdp_tokio::{
    complete_multitransport, perform_credssp_with_context, Framed, FramedRead, FramedWrite,
    NetworkClient,
};

use crate::embedded::connector_error;
use crate::error::{ProtoRdpError, Result};
use crate::problem::DisconnectKind;

/// How long a server may stay silent during the login and while it opens the
/// desktop. Logging in on the desktop itself comes later and has no limit.
pub(crate) const OPENING_TIMEOUT: Duration = Duration::from_secs(60);

/// Log in and go through the rest of the sequence. `nla`: whether a refused
/// login can be the reason when the server hangs up.
pub(crate) async fn finalize<S, N>(
    mut connector: ClientConnector,
    framed: &mut Framed<S>,
    network: &mut N,
    server_name: ServerName,
    server_public_key: Vec<u8>,
    nla: bool,
    opening_timeout: Duration,
) -> Result<ConnectionOutcome>
where
    S: FramedRead + FramedWrite,
    N: NetworkClient,
{
    if connector.should_perform_credssp() {
        let login = log_in(
            &mut connector,
            framed,
            network,
            server_name,
            server_public_key,
        );
        tokio::time::timeout(opening_timeout, login)
            .await
            .map_err(|_| ProtoRdpError::Timeout)?
            .map_err(|err| connector_error(&err, nla))?;
    }
    loop {
        if let Some(io_channel) = opening(&connector) {
            match tokio::time::timeout(opening_timeout, open(&mut connector, framed, io_channel))
                .await
            {
                Ok(step) => step.map_err(|err| opening_error(&err))?,
                Err(_) => {
                    return Err(ProtoRdpError::Connector {
                        detail: format!(
                            "no answer for {} s in state {}",
                            opening_timeout.as_secs(),
                            connector.state.name()
                        ),
                        problem: Some(DisconnectKind::NotReady),
                    });
                }
            }
        } else {
            tokio::time::timeout(opening_timeout, step(&mut connector, framed))
                .await
                .map_err(|_| ProtoRdpError::Timeout)?
                .map_err(|err| connector_error(&err, nla))?;
        }
        if let Some(outcome) = connector.state.take_outcome() {
            return Ok(outcome);
        }
    }
}

async fn log_in<S, N>(
    connector: &mut ClientConnector,
    framed: &mut Framed<S>,
    network: &mut N,
    server_name: ServerName,
    server_public_key: Vec<u8>,
) -> ConnectorResult<()>
where
    S: FramedRead + FramedWrite,
    N: NetworkClient,
{
    let (sequence, request) = CredsspSequence::init_for_connector(
        connector,
        server_name,
        server_public_key,
        CredsspAuth::Ntlm,
    )?;
    let mut buf = WriteBuf::new();
    let sequence =
        perform_credssp_with_context(framed, network, &mut buf, sequence, request).await?;
    connector.complete_credssp(sequence)
}

async fn step<S>(connector: &mut ClientConnector, framed: &mut Framed<S>) -> ConnectorResult<()>
where
    S: FramedRead + FramedWrite,
{
    if connector.should_perform_multitransport() {
        // Everything goes over this one connection.
        let refused = MultitransportResult::Failure(MultitransportResponsePdu::E_ABORT);
        return complete_multitransport(connector, framed, refused).await;
    }
    ironrdp_tokio::single_sequence_step(framed, connector, &mut WriteBuf::new()).await
}

/// The channel to look at while the server opens the desktop: the login and the
/// licence are done, the picture has not started.
fn opening(connector: &ClientConnector) -> Option<u16> {
    match &connector.state {
        // Where the connector waits for the first message after the licence.
        ClientConnectorState::MultitransportBootstrapping { io_channel_id, .. } => {
            Some(*io_channel_id)
        }
        ClientConnectorState::CapabilitiesExchange {
            connection_activation,
        }
        | ClientConnectorState::ConnectionFinalization {
            connection_activation,
        } => Some(connection_activation.io_channel_id()),
        _ => None,
    }
}

/// One step of the opening, without the messages that do not belong to it.
async fn open<S>(
    connector: &mut ClientConnector,
    framed: &mut Framed<S>,
    io_channel: u16,
) -> ConnectorResult<()>
where
    S: FramedRead + FramedWrite,
{
    let mut out = WriteBuf::new();
    let written = match connector.next_pdu_hint() {
        None => connector.step_no_input(&mut out)?,
        Some(hint) => {
            let frame = framed
                .read_by_hint(hint)
                .await
                .map_err(|err| ConnectorError::custom("read frame by hint", err))?;
            if let Some(name) = out_of_turn(&frame, io_channel) {
                tracing::info!(
                    "embedded rdp: {name} skipped in state {}",
                    connector.state.name()
                );
                return Ok(());
            }
            connector.step(&frame, framed.last_read_at(), &mut out)?
        }
    };
    if written.size().is_some() {
        framed
            .write_all(out.filled())
            .await
            .map_err(|err| ConnectorError::custom("write all", err))?;
    }
    Ok(())
}

/// The name of a message that only informs the client and may come before its
/// turn. The server draws the whole desktop once the sequence is through, so a
/// picture sent too early is not missed.
fn out_of_turn(frame: &[u8], io_channel: u16) -> Option<&'static str> {
    let ctx = mcs::decode_send_data_indication(frame).ok()?;
    if ctx.channel_id != io_channel {
        return None;
    }
    let ShareControlPdu::Data(header) = headers::decode_share_control(ctx).ok()?.pdu else {
        return None;
    };
    match header.share_data_pdu {
        ShareDataPdu::SaveSessionInfo(_) => Some("Save Session Info"),
        ShareDataPdu::Update(_) => Some("Update"),
        ShareDataPdu::Pointer(_) => Some("Pointer"),
        ShareDataPdu::PlaySound(_) => Some("Play Sound"),
        ShareDataPdu::SetKeyboardIndicators(_) => Some("Set Keyboard Indicators"),
        ShareDataPdu::SetKeyboardImeStatus(_) => Some("Set Keyboard IME Status"),
        _ => None,
    }
}

/// The login is behind us: a server that hangs up or answers something else now
/// has not refused it, it cannot show a desktop yet.
fn opening_error(err: &ConnectorError) -> ProtoRdpError {
    ProtoRdpError::Connector {
        detail: err.report().to_string(),
        problem: Some(DisconnectKind::from_opening(err)),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use ironrdp::connector::DesktopSize;
    use ironrdp::core::{decode, encode_vec};
    use ironrdp::pdu::mcs::{McsMessage, SendDataIndication};
    use ironrdp::pdu::nego::SecurityProtocol;
    use ironrdp::pdu::rdp::client_info::CompressionType;
    use ironrdp::pdu::rdp::headers::{
        CompressionFlags, ShareControlHeader, ShareDataHeader, StreamPriority,
    };
    use ironrdp::pdu::rdp::server_error_info::{
        ErrorInfo, ProtocolIndependentCode, ServerSetErrorInfoPdu,
    };
    use ironrdp::pdu::x224::X224;
    use ironrdp_acceptor::{accept_begin, accept_finalize, Acceptor, BeginResult};
    use ironrdp_tokio::TokioFramed;
    use tokio::io::{duplex, AsyncWriteExt as _, DuplexStream};

    use super::*;

    /// What the server puts in before one of its own messages.
    #[derive(Clone, Copy)]
    enum Early {
        Info(fn() -> ShareDataPdu),
        HangUp,
        Silence,
    }

    fn sign_in_report() -> ShareDataPdu {
        // INFOTYPE_LOGON_PLAINNOTIFY and its 576 bytes of padding, as Windows sends it.
        let mut body = vec![2, 0, 0, 0];
        body.extend([0; 576]);
        ShareDataPdu::SaveSessionInfo(decode(&body).unwrap())
    }

    fn error(code: ProtocolIndependentCode) -> ShareDataPdu {
        ShareDataPdu::ServerSetErrorInfo(ServerSetErrorInfoPdu(ErrorInfo::ProtocolIndependentCode(
            code,
        )))
    }

    fn frame(pdu: ShareDataPdu, channel_id: u16, share_id: u32) -> Vec<u8> {
        let header = ShareControlHeader {
            share_control_pdu: ShareControlPdu::Data(ShareDataHeader {
                share_data_pdu: pdu,
                stream_priority: StreamPriority::Medium,
                compression_flags: CompressionFlags::empty(),
                compression_type: CompressionType::K8,
            }),
            pdu_source: channel_id,
            share_id,
        };
        let message = McsMessage::SendDataIndication(SendDataIndication {
            initiator_id: channel_id,
            channel_id,
            user_data: Cow::Owned(encode_vec(&header).unwrap()),
        });
        encode_vec(&X224(message)).unwrap()
    }

    /// Whether the frame of the server is the one `early` goes before.
    type Place = fn(&ShareControlPdu) -> bool;
    fn demand_active(pdu: &ShareControlPdu) -> bool {
        matches!(pdu, ShareControlPdu::ServerDemandActive(_))
    }
    fn font_map(pdu: &ShareControlPdu) -> bool {
        matches!(pdu, ShareControlPdu::Data(data) if matches!(data.share_data_pdu, ShareDataPdu::FontMap(_)))
    }

    /// Hands the server's messages on and puts `early` in.
    async fn meddle(server: DuplexStream, client: DuplexStream, place: Place, early: Vec<Early>) {
        let (server_read, mut server_write) = tokio::io::split(server);
        let (mut client_read, mut client_write) = tokio::io::split(client);
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut client_read, &mut server_write).await;
        });
        let mut frames = TokioFramed::new(server_read);
        while let Ok((_, bytes)) = frames.read_pdu().await {
            let found = mcs::decode_send_data_indication(&bytes)
                .and_then(headers::decode_share_control)
                .ok()
                .filter(|ctx| place(&ctx.pdu));
            if let Some(ctx) = found {
                for early in &early {
                    match early {
                        Early::Info(pdu) => client_write
                            .write_all(&frame(pdu(), ctx.channel_id, ctx.share_id))
                            .await
                            .unwrap(),
                        Early::HangUp => {
                            client_write.shutdown().await.unwrap();
                            return;
                        }
                        Early::Silence => std::future::pending().await,
                    }
                }
            }
            if client_write.write_all(&bytes).await.is_err() {
                return;
            }
        }
    }

    async fn client(server: DuplexStream, nla: bool) -> Result<ConnectionOutcome> {
        let config =
            crate::embedded::tests::config_for("server", 3389, nla, crate::CertificateCheck::Off);
        let mut config = crate::embedded::build_connector_config(&config, 800, 600);
        config.enable_credssp = nla;
        let mut connector = ClientConnector::new(config, "127.0.0.1:3389".parse().unwrap());
        let mut framed = TokioFramed::new(server);
        let upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .unwrap();
        let _ = ironrdp_tokio::mark_as_upgraded(upgrade, &mut connector);
        finalize(
            connector,
            &mut framed,
            &mut crate::embedded::NoopNetworkClient,
            ServerName::new("server"),
            Vec::new(),
            nla,
            Duration::from_millis(300),
        )
        .await
    }

    /// The whole sequence against IronRDP's own server side, without real TLS.
    async fn connect(place: Place, early: Vec<Early>) -> Result<ConnectionOutcome> {
        let (server_end, server_wire) = duplex(1 << 16);
        let (client_wire, client_end) = duplex(1 << 16);
        let size = DesktopSize {
            width: 800,
            height: 600,
        };
        let server = async move {
            let mut acceptor = Acceptor::new(SecurityProtocol::SSL, size, Vec::new(), None);
            let framed = TokioFramed::new(server_end);
            let Ok(BeginResult::ShouldUpgrade(stream)) = accept_begin(framed, &mut acceptor).await
            else {
                panic!("no TLS asked for");
            };
            acceptor.mark_security_upgrade_as_done();
            let _ = accept_finalize(TokioFramed::new(stream), &mut acceptor).await;
        };
        tokio::select! {
            biased;
            done = client(client_end, false) => done,
            () = async { tokio::join!(server, meddle(server_wire, client_wire, place, early)); std::future::pending::<()>().await } => unreachable!(),
        }
    }

    fn connected(outcome: Result<ConnectionOutcome>) {
        assert!(
            matches!(outcome, Ok(ConnectionOutcome::Connected(_))),
            "{:?}",
            outcome.err()
        );
    }

    #[tokio::test]
    async fn a_server_that_is_silent_at_the_login_is_given_up() {
        for nla in [false, true] {
            let (mut server, client_end) = duplex(1 << 16);
            // X.224 connection confirm, for TLS or for NLA. Nothing after it.
            let chosen = if nla { 2 } else { 1 };
            let confirm = [
                0x03, 0, 0, 0x13, 0x0e, 0xd0, 0, 0, 0x12, 0x34, 0, 0x02, 0, 0x08, 0, chosen, 0, 0,
                0,
            ];
            server.write_all(&confirm).await.unwrap();
            let done = tokio::time::timeout(Duration::from_secs(20), client(client_end, nla));
            let err = done.await.expect("does not wait for ever").unwrap_err();
            assert!(matches!(err, ProtoRdpError::Timeout), "{err:?}");
        }
    }

    #[tokio::test]
    async fn an_early_sign_in_report_does_not_end_the_connection() {
        connected(connect(demand_active, vec![]).await);
        for place in [demand_active, font_map] {
            connected(connect(place, vec![Early::Info(sign_in_report)]).await);
            let more: Vec<Early> = vec![
                Early::Info(|| ShareDataPdu::Update(vec![3, 0])),
                Early::Info(sign_in_report),
                Early::Info(|| ShareDataPdu::SetKeyboardIndicators(vec![0; 4])),
            ];
            connected(connect(place, more).await);
        }
    }

    #[tokio::test]
    async fn a_server_that_opens_no_desktop_is_not_a_refused_login() {
        for (early, kind) in [
            (vec![Early::HangUp], DisconnectKind::NotReady),
            (
                vec![Early::Info(sign_in_report), Early::Silence],
                DisconnectKind::NotReady,
            ),
            // Not one that only informs.
            (
                vec![Early::Info(|| ShareDataPdu::ShutdownDenied)],
                DisconnectKind::NotReady,
            ),
            (
                vec![Early::Info(|| error(ProtocolIndependentCode::ServerReboot))],
                DisconnectKind::NotReady,
            ),
            (
                vec![Early::Info(|| {
                    error(ProtocolIndependentCode::ServerInsufficientPrivileges)
                })],
                DisconnectKind::NotAllowed,
            ),
        ] {
            for place in [demand_active, font_map] {
                let err = connect(place, early.clone()).await.unwrap_err();
                assert_eq!(err.problem(), Some(kind), "{err}");
            }
        }
    }
}
