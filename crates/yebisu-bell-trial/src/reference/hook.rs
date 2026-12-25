//! `hook claude`: hands the event to the program and prints its decision. Any
//! problem ends in silence, so the terminal dialog stays as it is.

use std::io::Write as _;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use yebisu_bell_trial::{Error, Result};

use crate::config::state;
use crate::mutant::Mutant;

const LONGEST: u64 = 8 * 1024 * 1024;

pub async fn run() -> Result<()> {
    let io = |source| Error::Io {
        action: "talk to the program",
        source,
    };
    let mut event = Vec::new();
    tokio::io::stdin()
        .take(LONGEST)
        .read_to_end(&mut event)
        .await
        .map_err(io)?;
    // One line per message: the event may be formatted over several.
    let event: serde_json::Value = serde_json::from_slice(&event)?;
    let path = state()?.join("bell.sock");
    let connect = tokio::time::timeout(Duration::from_millis(200), UnixStream::connect(path));
    let stream = connect.await.map_err(|_| Error::Task)?.map_err(io)?;
    let (reader, mut writer) = stream.into_split();
    writer
        .write_all(format!("{event}\n").as_bytes())
        .await
        .map_err(io)?;
    let mut line = String::new();
    BufReader::new(reader)
        .read_line(&mut line)
        .await
        .map_err(io)?;
    let line = line.trim_end();
    if line.is_empty() {
        return Ok(());
    }
    let line = if Mutant::from_environment()?.is("answers-twice") {
        format!("{line}\n{line}")
    } else {
        line.to_owned()
    };
    let printed = {
        let mut stdout = std::io::stdout();
        stdout
            .write_all(line.as_bytes())
            .and_then(|()| stdout.flush())
            .is_ok()
    };
    let word: &[u8] = if printed { b"printed\n" } else { b"failed\n" };
    writer.write_all(word).await.map_err(io)?;
    if Mutant::from_environment()?.is("lingers") {
        tokio::time::sleep(Duration::from_millis(2500)).await;
    }
    Ok(())
}
