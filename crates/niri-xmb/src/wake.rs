//! Non-blocking self-pipe used by background workers (Niri, control socket,
//! gamepad) to wake the daemon event loop without coupling them to Wayland.

use anyhow::{Context, Result};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

#[derive(Clone)]
pub struct WakeHandle {
    writer: Arc<UnixStream>,
}

impl WakeHandle {
    pub fn wake(&self) {
        let mut writer = &*self.writer;
        match writer.write(&[1]) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => tracing::debug!(%error, "event-loop wake failed"),
        }
    }
}

pub struct WakePipe {
    reader: UnixStream,
    handle: WakeHandle,
}

impl WakePipe {
    pub fn new() -> Result<Self> {
        let (reader, writer) =
            UnixStream::pair().context("failed to create event-loop wake pipe")?;
        reader
            .set_nonblocking(true)
            .context("failed to configure wake reader")?;
        writer
            .set_nonblocking(true)
            .context("failed to configure wake writer")?;
        Ok(Self {
            reader,
            handle: WakeHandle {
                writer: Arc::new(writer),
            },
        })
    }

    pub fn handle(&self) -> WakeHandle {
        self.handle.clone()
    }

    pub(crate) fn as_fd(&self) -> BorrowedFd<'_> {
        self.reader.as_fd()
    }

    pub(crate) fn drain(&self) {
        let mut reader = &self.reader;
        let mut bytes = [0; 64];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Shutdown;

    #[test]
    fn drain_clears_pending_wakes_and_exits_on_eof() {
        let pipe = WakePipe::new().unwrap();
        let handle = pipe.handle();
        handle.wake();
        handle.wake();
        pipe.drain();

        // Closing the write half produces EOF (Ok(0)); drain must terminate cleanly.
        handle.writer.shutdown(Shutdown::Both).unwrap();
        pipe.drain();
    }
}
