use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::windows::named_pipe::ServerOptions;
use crate::logger::log;
use crate::models::HookMessage;

pub const PIPE_NAME: &str = r"\\.\pipe\claude-toast-buddy";

/// Receives hook messages from the pipe and forwards them via `sender`.
/// Runs on the tokio runtime; never touches Win32 UI directly.
pub async fn run(
    sender: tokio::sync::mpsc::UnboundedSender<HookMessage>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) {
    loop {
        let server = match ServerOptions::new()
            .first_pipe_instance(false)
            .create(PIPE_NAME)
        {
            Ok(s) => s,
            Err(e) => { log(&format!("PipeServer create error: {e}")); return; }
        };

        tokio::select! {
            _ = &mut stop => break,
            res = server.connect() => {
                match res {
                    Ok(()) => {
                        let tx = sender.clone();
                        tokio::spawn(handle_client(
                            server, tx,
                        ));
                    }
                    Err(e) => log(&format!("PipeServer connect error: {e}")),
                }
            }
        }
    }
}

async fn handle_client(
    pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    sender: tokio::sync::mpsc::UnboundedSender<HookMessage>,
) {
    let mut reader = BufReader::new(pipe);
    let mut line = String::new();
    if let Err(e) = reader.read_line(&mut line).await {
        log(&format!("PipeServer read error: {e}"));
        return;
    }
    let line = line.trim();
    if line.is_empty() { return; }

    match serde_json::from_str::<HookMessage>(line) {
        Ok(msg) => {
            log(&format!("Hook: kind={:?} pid={} dir={:?}",
                msg.kind, msg.pid, msg.project_dir));
            let _ = sender.send(msg);
        }
        Err(e) => log(&format!("PipeServer json error: {e} — line: {line}")),
    }
}
