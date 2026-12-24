// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2008 dhewg

//! The serial device of a USB Gecko.

use std::fs::File;
use std::io::{self, Write};

use rustix::fs::{Mode, OFlags};
use rustix::termios::{ControlModes, OptionalActions, QueueSelector};

/// A USB Gecko opened in raw mode. Writes return when the data has left.
pub struct Gecko(File);

impl Gecko {
    pub fn open(device: &str) -> io::Result<Self> {
        // Non-blocking only for the open, which would wait for a carrier.
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::SYNC | OFlags::NONBLOCK;
        let fd = rustix::fs::open(device, flags, Mode::empty())?;
        rustix::fs::fcntl_setfl(&fd, OFlags::empty())?;
        let mut settings = rustix::termios::tcgetattr(&fd)?;
        settings.make_raw();
        settings.control_modes |=
            ControlModes::CRTSCTS | ControlModes::CS8 | ControlModes::CLOCAL | ControlModes::CREAD;
        rustix::termios::tcsetattr(&fd, OptionalActions::Now, &settings)?;
        rustix::termios::tcflush(&fd, QueueSelector::IOFlush)?;
        Ok(Self(fd.into()))
    }
}

impl Write for Gecko {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.0.write(data)?;
        rustix::termios::tcdrain(&self.0)?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
