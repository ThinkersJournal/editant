// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stdio streams handed to rmcp, with JSON-RPC's Parse error restored.
//!
//! rmcp 3 ignores a line it cannot parse (modelcontextprotocol/rust-sdk#938), so
//! the sender waits forever. JSON-RPC 2.0 asks for error -32700 with a null id.
//! A relay answers such lines itself and passes every other byte through.

use rmcp::transport::async_rw::DEFAULT_MAX_LINE_LENGTH;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const PARSE_ERROR: &[u8] =
    br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#;
const BUFFER: usize = 64 * 1024;

/// Returns the reader and writer to serve on, and the task that owns `output`.
/// Await the task after the service ends so the last replies are flushed.
pub fn answering_parse_errors<I, O>(
    input: I,
    output: O,
) -> (DuplexStream, DuplexStream, JoinHandle<std::io::Result<()>>)
where
    I: AsyncRead + Unpin + Send + 'static,
    O: AsyncWrite + Unpin + Send + 'static,
{
    let (to_server, server_reads) = tokio::io::duplex(BUFFER);
    let (server_writes, from_server) = tokio::io::duplex(BUFFER);
    let (errors, pending) = mpsc::channel(16);
    tokio::spawn(async move {
        if let Err(e) = relay_input(BufReader::new(input), to_server, errors).await {
            tracing::error!("Error relaying stdin: {e}");
        }
    });
    let writer = tokio::spawn(relay_output(from_server, output, pending));
    (server_reads, server_writes, writer)
}

async fn relay_input<I: AsyncBufRead + Unpin>(
    mut input: I,
    mut server: DuplexStream,
    errors: mpsc::Sender<()>,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    // Set once a line outgrows rmcp's limit: the rest goes straight through, so
    // rmcp rejects it and this relay never buffers more than the limit.
    let mut passing = false;
    loop {
        let chunk = input.fill_buf().await?;
        if chunk.is_empty() {
            // An unterminated trailing line is not a message; rmcp drops it too.
            return Ok(());
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let take = newline.map_or(chunk.len(), |i| i + 1);
        if passing {
            server.write_all(&chunk[..take]).await?;
            passing = newline.is_none();
        } else {
            line.extend_from_slice(&chunk[..take]);
            if line.len() > DEFAULT_MAX_LINE_LENGTH {
                server.write_all(&line).await?;
                line.clear();
                passing = newline.is_none();
            } else if newline.is_some() {
                if is_unparsable(&line) {
                    // Closed only when the output side is gone.
                    let _ = errors.send(()).await;
                } else {
                    server.write_all(&line).await?;
                }
                line.clear();
            }
        }
        input.consume(take);
    }
}

/// The class rmcp ignores: not JSON, or nested past serde_json's limit.
fn is_unparsable(line: &[u8]) -> bool {
    !line.trim_ascii().is_empty()
        && serde_json::from_slice::<serde_json::Value>(line)
            .is_err_and(|e| e.is_syntax() || e.is_eof())
}

async fn relay_output<O: AsyncWrite + Unpin>(
    from_server: DuplexStream,
    mut output: O,
    mut errors: mpsc::Receiver<()>,
) -> std::io::Result<()> {
    // `next_segment` is cancel-safe, so a partial reply survives the select.
    let mut replies = BufReader::new(from_server).split(b'\n');
    loop {
        let line = tokio::select! {
            biased;
            Some(()) = errors.recv() => PARSE_ERROR.to_vec(),
            reply = replies.next_segment() => match reply? {
                Some(reply) => reply,
                None => break,
            },
        };
        output.write_all(&line).await?;
        output.write_all(b"\n").await?;
        output.flush().await?;
    }
    while errors.try_recv().is_ok() {
        output.write_all(PARSE_ERROR).await?;
        output.write_all(b"\n").await?;
    }
    output.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    /// What reaches the server, and what reaches the client, for `input`.
    async fn relay(input: Vec<u8>) -> (Vec<u8>, String) {
        let (mut client, output) = tokio::io::duplex(BUFFER);
        let (mut reads, writes, writer) =
            answering_parse_errors(std::io::Cursor::new(input), output);
        let mut forwarded = Vec::new();
        reads.read_to_end(&mut forwarded).await.unwrap();
        drop(writes);
        writer.await.unwrap().unwrap();
        let mut replies = String::new();
        client.read_to_string(&mut replies).await.unwrap();
        (forwarded, replies)
    }

    #[tokio::test]
    async fn answers_garbage_and_deep_nesting_and_forwards_the_rest() {
        let deep = format!("{}{}\n", "[".repeat(400), "]".repeat(400));
        let input = format!("not json\n{{\"a\":1}}\n\n{deep}{{\"b\":\n[2]\n");
        let (forwarded, replies) = relay(input.into_bytes()).await;
        assert_eq!(forwarded, b"{\"a\":1}\n\n[2]\n");
        let expected = format!("{}\n", std::str::from_utf8(PARSE_ERROR).unwrap()).repeat(3);
        assert_eq!(replies, expected);
    }

    #[tokio::test]
    async fn leaves_an_over_long_line_for_rmcp_to_reject() {
        let mut input = vec![b'x'; DEFAULT_MAX_LINE_LENGTH + 10];
        input.extend_from_slice(b"\n[1]\n");
        let (forwarded, replies) = relay(input.clone()).await;
        assert!(forwarded == input);
        assert_eq!(replies, "");
    }

    #[tokio::test]
    async fn a_line_of_exactly_the_limit_is_still_checked() {
        let mut input = vec![b'x'; DEFAULT_MAX_LINE_LENGTH - 1];
        input.push(b'\n');
        let (forwarded, replies) = relay(input).await;
        assert!(forwarded.is_empty());
        assert_eq!(
            replies,
            format!("{}\n", std::str::from_utf8(PARSE_ERROR).unwrap())
        );
    }
}
