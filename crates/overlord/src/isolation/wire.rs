//! The spawner's protocol, over one Unix stream connection per request: the client sends one frame (a big-endian `u32`
//! length, then that many bytes of JSON [`Request`]) whose first byte carries the child's three stdio descriptors
//! (`SCM_RIGHTS`) for a spawn; the spawner answers with newline-delimited JSON [`Reply`] lines. A spawn's connection
//! stays open until its child exits: `started`, then `exited`.

use std::collections::BTreeMap;
use std::io::{self, IoSlice, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use serde::{Deserialize, Serialize};

/// The largest frame either side accepts: an environment and an argv, never more.
pub const MAX_FRAME: usize = 1024 * 1024;
/// The descriptors a spawn carries: the child's stdin, stdout and stderr, in that order.
pub const SPAWN_FDS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Run `argv` as `user` (one of the spawner's allowed users) with exactly `env`, in `cwd`, on the three descriptors
    /// the frame carries; `group`: the child leads a process group of its own.
    Spawn {
        user: String,
        argv: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: String,
        group: bool,
    },
    /// `kill(pid, signal)`, or `kill(-pid, signal)` with `group`; only for a child this spawner started and still runs.
    Signal { pid: u32, signal: i32, group: bool },
    /// SIGKILL every process whose real uid is `user`'s (a pool user whose session ended): its next tenant must find
    /// nothing of the previous one running.
    Reap { user: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Started {
        pid: u32,
    },
    /// The child's raw wait status (`ExitStatusExt::from_raw`).
    Exited {
        status: i32,
    },
    Done {
        ok: bool,
    },
    Refused {
        error: String,
    },
}

/// Send `request` as one frame on `socket`, `fds` riding with its first byte.
pub fn send_request(socket: &impl AsFd, request: &Request, fds: &[OwnedFd]) -> io::Result<()> {
    let json = serde_json::to_vec(request).map_err(io::Error::other)?;
    let len = u32::try_from(json.len())
        .ok()
        .filter(|_| json.len() <= MAX_FRAME)
        .ok_or_else(|| io::Error::other("spawner request too large"))?;
    let mut frame = Vec::with_capacity(4 + json.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&json);
    let borrowed: Vec<_> = fds.iter().map(AsFd::as_fd).collect();
    let mut space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(SPAWN_FDS))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !borrowed.is_empty() && !control.push(SendAncillaryMessage::ScmRights(&borrowed)) {
        return Err(io::Error::other(
            "too many descriptors for one spawner frame",
        ));
    }
    let sent = sendmsg(
        socket,
        &[IoSlice::new(&frame)],
        &mut control,
        SendFlags::empty(),
    )?;
    let rest = frame.get(sent..).unwrap_or_default();
    if !rest.is_empty() {
        let mut stream = SocketWriter(socket);
        stream.write_all(rest)?;
    }
    Ok(())
}

/// Read one frame from `socket`: the request and the descriptors that came with it.
pub fn recv_request(socket: &impl AsFd) -> io::Result<(Request, Vec<OwnedFd>)> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(SPAWN_FDS))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let got = recvmsg(
        socket,
        &mut [IoSliceMut::new(&mut buf)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )?;
    let mut fds = Vec::new();
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(rights) = message {
            fds.extend(rights);
        }
    }
    let mut bytes = buf.get(..got.bytes).unwrap_or_default().to_vec();
    let mut reader = SocketReader(socket);
    while bytes.len() < 4 {
        read_more(&mut reader, &mut bytes)?;
    }
    let len = bytes
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map(u32::from_be_bytes)
        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
    if len > MAX_FRAME {
        return Err(io::Error::other("spawner frame too large"));
    }
    while bytes.len() < 4 + len {
        read_more(&mut reader, &mut bytes)?;
    }
    let request = serde_json::from_slice(bytes.get(4..4 + len).unwrap_or_default())
        .map_err(io::Error::other)?;
    Ok((request, fds))
}

fn read_more(reader: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<()> {
    let mut chunk = [0u8; 8192];
    let n = reader.read(&mut chunk)?;
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "spawner frame cut short",
        ));
    }
    bytes.extend_from_slice(chunk.get(..n).unwrap_or_default());
    Ok(())
}

/// One reply line.
pub fn write_reply(out: &mut impl Write, reply: &Reply) -> io::Result<()> {
    let mut line = serde_json::to_vec(reply).map_err(io::Error::other)?;
    line.push(b'\n');
    out.write_all(&line)?;
    out.flush()
}

struct SocketWriter<'a, F: AsFd>(&'a F);

impl<F: AsFd> Write for SocketWriter<'_, F> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(rustix::io::write(self.0, buf)?)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct SocketReader<'a, F: AsFd>(&'a F);

impl<F: AsFd> Read for SocketReader<'_, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Ok(rustix::io::read(self.0, buf)?)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_request_crosses_with_its_descriptors_and_a_reply_comes_back_as_a_line() {
        let (a, b) = UnixStream::pair().unwrap();
        let (r, w) = std::io::pipe().unwrap();
        let request = Request::Spawn {
            user: "overlord-s01".to_owned(),
            argv: vec!["omp".to_owned(); 3000],
            env: BTreeMap::from([("HOME".to_owned(), "/h".to_owned())]),
            cwd: "/w".to_owned(),
            group: true,
        };
        let sender = std::thread::spawn({
            let request = request.clone();
            move || send_request(&a, &request, &[OwnedFd::from(r)]).map(|()| a)
        });
        let (got, fds) = recv_request(&b).unwrap();
        assert_eq!(got, request);
        assert_eq!(fds.len(), 1);
        let a = sender.join().unwrap().unwrap();
        // The descriptor that crossed is the pipe's read end: what goes into the write end comes out of it.
        let mut w = w;
        w.write_all(b"x").unwrap();
        drop(w);
        let mut read_end = std::fs::File::from(fds.into_iter().next().unwrap());
        let mut text = String::new();
        read_end.read_to_string(&mut text).unwrap();
        assert_eq!(text, "x");
        let mut b = b;
        write_reply(&mut b, &Reply::Started { pid: 7 }).unwrap();
        let mut line = String::new();
        BufReader::new(a).read_line(&mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<Reply>(&line).unwrap(),
            Reply::Started { pid: 7 }
        );
    }
}
