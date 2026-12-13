//! Opt-in local CLI transport. The client owns all output paths. Chrome stays
//! alive, but each request gets a new disposable browser context.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use futures::{StreamExt, stream::FuturesUnordered};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::timeout;

use crate::capture::{CapturedImage, Opts, Session, Shot, Viewport};

#[derive(Debug, clap::Args)]
pub struct ServeArgs {
    /// Private local socket for clients using --socket
    #[arg(long)]
    socket: PathBuf,
    /// Chrome/Chromium binary
    #[arg(long, env = "CHROME")]
    chrome: Option<PathBuf>,
}

fn check_peer(stream: &UnixStream) -> Result<()> {
    // A connected local pair gives us the process's own credentials without
    // trusting environment variables or the owner of a caller-supplied path.
    let (local, _peer) = UnixStream::pair()?;
    ensure!(
        stream.peer_cred()?.uid() == local.peer_cred()?.uid(),
        "Iris socket belongs to another user"
    );
    Ok(())
}

// One length-prefixed JSON request and response header per connection.
// The image follows as raw bytes, avoiding a second base64 round trip.
const MAX_HEADER: usize = 1024 * 1024;

async fn send(stream: &mut UnixStream, value: impl serde::Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(&value)?;
    ensure!(
        bytes.len() <= MAX_HEADER,
        "Iris socket header exceeds 1 MiB"
    );
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    Ok(())
}

async fn receive<T: serde::de::DeserializeOwned>(stream: &mut UnixStream) -> Result<T> {
    let size = stream.read_u32().await? as usize;
    ensure!(size <= MAX_HEADER, "Iris socket header exceeds 1 MiB");
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub async fn capture(socket: &Path, url: &str, opts: &Opts) -> Result<CapturedImage> {
    let budget = opts
        .timeout
        .saturating_mul(2)
        .saturating_add(Duration::from_secs(10));
    timeout(budget, request(socket, url, opts))
        .await
        .context("timed out waiting for Iris server")?
}

async fn request(socket: &Path, url: &str, opts: &Opts) -> Result<CapturedImage> {
    let mut stream = UnixStream::connect(socket)
        .await
        .with_context(|| format!("connecting to Iris at {}", socket.display()))?;
    check_peer(&stream)?;
    send(&mut stream, (url, opts)).await?;
    let response: Result<Shot, String> = receive(&mut stream).await?;
    let shot = response.map_err(anyhow::Error::msg)?;
    let mut data = Vec::new();
    stream.take(shot.bytes).read_to_end(&mut data).await?;
    ensure!(shot.bytes == data.len() as u64, "incomplete Iris image");
    Ok(CapturedImage { shot, data })
}

async fn handle(session: &Session, mut stream: UnixStream) -> Result<()> {
    check_peer(&stream)?;
    let (url, opts): (String, Opts) =
        timeout(Duration::from_secs(5), receive(&mut stream)).await??;
    let result = session.capture(&url, &opts).await;
    timeout(Duration::from_secs(10), async {
        let header = result
            .as_ref()
            .map(|image| &image.shot)
            .map_err(|err| format!("{err:#}"));
        send(&mut stream, header).await?;
        if let Ok(image) = result {
            stream.write_all(&image.data).await?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

async fn listen(listener: UnixListener, session: &Session) -> Result<()> {
    let mut requests = FuturesUnordered::new();
    let signal = crate::mcp::shutdown_signal();
    tokio::pin!(signal);
    loop {
        tokio::select! {
            result = &mut signal => return result,
            next = listener.accept(), if requests.len() < 4 => {
                let (stream, _) = next?;
                requests.push(handle(session, stream));
            }
            Some(result) = requests.next(), if !requests.is_empty() => {
                if let Err(error) = result {
                    eprintln!("Iris connection closed: {error}");
                }
            }
        }
    }
}

pub async fn run(args: ServeArgs) -> Result<()> {
    let listener = UnixListener::bind(&args.socket)
        .with_context(|| format!("binding Iris socket {}", args.socket.display()))?;
    let result = async {
        std::fs::set_permissions(&args.socket, std::fs::Permissions::from_mode(0o600))?;
        let session = Session::launch(args.chrome, Viewport::desktop())
            .await?
            .isolated_server();
        eprintln!("Iris ready at {}", args.socket.display());
        let result = listen(listener, &session).await;
        session.close().await;
        result
    }
    .await;
    let _ = std::fs::remove_file(&args.socket);
    result
}
