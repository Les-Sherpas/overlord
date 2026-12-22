use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt as _};

/// The maximum CDP payload size, excluding the terminating NUL.
pub(super) const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Reads one NUL-terminated frame, without the delimiter. Partial payload stays in `buf` if the read is cancelled.
pub(super) async fn read_frame<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    limit: usize,
) -> io::Result<Option<Vec<u8>>> {
    loop {
        let available = reader.fill_buf().await?;
        let Some(chunk) = available.split_inclusive(|&byte| byte == 0).next() else {
            return Ok(None);
        };
        let terminated = chunk.last() == Some(&0);
        let payload_len = chunk.len() - usize::from(terminated);
        if payload_len > limit.saturating_sub(buf.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("CDP frame exceeds {limit} bytes"),
            ));
        }
        let needed = buf.len() + chunk.len();
        if needed > buf.capacity() {
            let capacity = needed
                .max(buf.capacity().saturating_mul(2))
                .min(limit.saturating_add(1));
            buf.reserve_exact(capacity - buf.len());
        }
        buf.extend_from_slice(chunk);
        let consumed = chunk.len();
        reader.consume(consumed);
        if terminated {
            buf.pop();
            return Ok(Some(std::mem::take(buf)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncWriteExt as _, BufReader, duplex};

    #[tokio::test]
    async fn rejects_cdp_frame_over_limit_with_or_without_a_delimiter() -> io::Result<()> {
        let terminated: &[u8] = b"abcd\0";
        let mut reader = BufReader::with_capacity(3, terminated);
        let mut buf = Vec::new();
        assert_eq!(
            read_frame(&mut reader, &mut buf, 3)
                .await
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
        assert_eq!(buf, b"abc");

        let (mut sender, receiver) = duplex(8);
        sender.write_all(b"abcd").await?;
        let mut reader = BufReader::new(receiver);
        let mut buf = Vec::new();
        // The writer is still open; rejection must not need EOF or another byte.
        let result = tokio::select! {
            biased;
            read = read_frame(&mut reader, &mut buf, 3) => Some(read),
            () = std::future::ready(()) => None,
        };
        assert_eq!(
            result.and_then(Result::err).map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
        assert_eq!(buf, Vec::<u8>::new());
        Ok(())
    }

    #[tokio::test]
    async fn resumes_a_cancelled_cdp_frame_read_up_to_the_exact_limit() -> io::Result<()> {
        let (mut sender, receiver) = duplex(8);
        let mut reader = BufReader::new(receiver);
        let mut buf = Vec::new();
        sender.write_all(b"ab").await?;
        let completed = tokio::select! {
            biased;
            _ = read_frame(&mut reader, &mut buf, 3) => true,
            () = std::future::ready(()) => false,
        };
        assert!(!completed);
        assert_eq!(buf, b"ab");

        sender.write_all(b"c\0\0z\0").await?;
        assert_eq!(
            read_frame(&mut reader, &mut buf, 3).await?,
            Some(b"abc".to_vec())
        );
        assert_eq!(
            read_frame(&mut reader, &mut buf, 3).await?,
            Some(Vec::new())
        );
        assert_eq!(
            read_frame(&mut reader, &mut buf, 3).await?,
            Some(b"z".to_vec())
        );
        Ok(())
    }
}
