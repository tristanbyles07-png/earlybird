//! Carrying people's pictures between copies. Each is asked for and sent on a stream of its own: the id one way, then the
//! size and the picture back. Copies from before pictures never answer.

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use earlybird_core::{MAX_PICTURE_BYTES, PictureId, picture_id};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::time::timeout;

/// How long to wait for the start of an answer, and for all of it.
const ANSWER: Duration = Duration::from_secs(10);
const WHOLE: Duration = Duration::from_secs(300);
/// Pictures go out at no more than about 10 Mbit/s, so that a call going on at the same time does not suffer.
const PIECE: usize = 32 * 1024;
const PAUSE: Duration = Duration::from_millis(25);

/// Asks for a picture. The bytes are the right ones: anything else is refused.
pub(crate) async fn fetch(connection: Connection, id: PictureId) -> Result<Vec<u8>> {
    let (mut send, mut recv) = timeout(ANSWER, connection.open_bi()).await??;
    send.write_all(&id).await?;
    send.finish()?;
    let mut size = [0; 4];
    timeout(ANSWER, recv.read_exact(&mut size)).await.context("no answer")??;
    let size = u32::from_le_bytes(size) as usize;
    ensure!(size > 0, "they do not have it");
    ensure!(size <= MAX_PICTURE_BYTES, "it is too large");
    let data = timeout(WHOLE, recv.read_to_end(size)).await.context("it took too long")??;
    ensure!(picture_id(&data) == id, "it is not the picture we asked for");
    Ok(data)
}

pub(crate) async fn read_request(recv: &mut RecvStream) -> Result<PictureId> {
    let mut id = [0; 32];
    timeout(ANSWER, recv.read_exact(&mut id)).await.context("no question")??;
    Ok(id)
}

/// Answers a request. `None` says we do not have it.
pub(crate) async fn answer(mut send: SendStream, data: Option<Vec<u8>>) -> Result<()> {
    let data = data.unwrap_or_default();
    // Messages go first.
    send.set_priority(-1)?;
    timeout(WHOLE, async {
        send.write_all(&(data.len() as u32).to_le_bytes()).await?;
        for piece in data.chunks(PIECE) {
            send.write_all(piece).await?;
            tokio::time::sleep(PAUSE).await;
        }
        send.finish()?;
        anyhow::Ok(())
    })
    .await?
}
