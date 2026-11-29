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
        while reader.read(&mut bytes).is_ok() {}
    }
}
