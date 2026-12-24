// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2008 dhewg

//! The upload protocol of the Homebrew Channel, over TCP or a USB Gecko.

use std::fmt;
use std::io::{self, Write};

#[cfg(unix)]
pub mod gecko;

/// Version of the protocol, and of the wiiload this follows.
pub const VERSION: [u8; 3] = [0, 5, 1];
/// Port the Homebrew Channel listens on.
pub const TCP_PORT: u16 = 4299;
const MAX_ARGS_LEN: usize = 1024;

/// How the data is split, and how often a dot is printed.
#[derive(Clone, Copy)]
pub struct Blocks {
    size: usize,
    per_dot: usize,
}

impl Blocks {
    pub const TCP: Self = Self {
        size: 4 * 1024,
        per_dot: 16,
    };
    pub const GECKO: Self = Self {
        size: 63_488,
        per_dot: 1,
    };
}

#[derive(Debug)]
pub enum Error {
    ArgumentsTooLong,
    /// The compressed stream is more than 2% larger than the file.
    Incompressible,
    TooLarge,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ArgumentsTooLong => f.write_str("argument string too long"),
            // -5 is Z_BUF_ERROR, which zlib reports here.
            Self::Incompressible => f.write_str("error compressing data: -5"),
            Self::TooLarge => f.write_str("the file is too large"),
            Self::Io(error) => write!(f, "{}", describe(error)),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The message of an I/O error without the error number, like `strerror`.
pub fn describe(error: &io::Error) -> String {
    let mut text = error.to_string();
    if let Some(at) = text.find(" (os error ") {
        text.truncate(at);
    }
    text
}

/// What goes over the wire for one upload.
pub struct Upload {
    data: Vec<u8>,
    /// Size before compression, 0 for data sent as it is.
    uncompressed: u32,
    args: Vec<u8>,
}

impl Upload {
    /// Compresses `file` unless it is a ZIP archive or would not get smaller.
    ///
    /// `args` are the strings the program on the console gets, see
    /// [`arguments`].
    pub fn new(file: Vec<u8>, args: Vec<u8>, log: &mut impl Write) -> Result<Self, Error> {
        let size = u32::try_from(file.len()).map_err(|_| Error::TooLarge)?;
        let mut upload = Self {
            data: file,
            uncompressed: 0,
            args,
        };
        if upload.data.starts_with(b"PK\x03\x04") {
            return Ok(upload);
        }
        write!(log, "compressing {size} bytes...")?;
        log.flush()?;
        let packed = zlib6::compress(&upload.data);
        // wiiload gives zlib a buffer of this size and fails beyond it.
        if packed.len() > (size as f32 * 1.02) as usize {
            return Err(Error::Incompressible);
        }
        if packed.len() < upload.data.len() {
            let ratio = 100.0 * packed.len() as f32 / size as f32;
            writeln!(log, " {ratio:.2}%")?;
            upload.data = packed;
            upload.uncompressed = size;
        } else {
            writeln!(log, " compressed size gained size, discarding")?;
        }
        Ok(upload)
    }

    /// Writes the whole upload to `out`, reporting progress to `log`.
    pub fn send(
        &self,
        out: &mut impl Write,
        blocks: Blocks,
        log: &mut impl Write,
    ) -> io::Result<()> {
        // Upload checks both sizes.
        let length = self.data.len() as u32;
        let args_length = self.args.len() as u16;
        writeln!(log, "sending upload request")?;
        out.write_all(b"HAXX")?;
        let [major, minor, _] = VERSION;
        let [high, low] = args_length.to_be_bytes();
        out.write_all(&[major, minor, high, low])?;
        writeln!(log, "sending file size ({length} bytes)")?;
        out.write_all(&length.to_be_bytes())?;
        out.write_all(&self.uncompressed.to_be_bytes())?;
        write!(log, "sending data")?;
        log.flush()?;
        for (index, block) in self.data.chunks(blocks.size).enumerate() {
            out.write_all(block)?;
            if (index + 1) % blocks.per_dot == 0 {
                write!(log, ".")?;
                log.flush()?;
            }
        }
        writeln!(log)?;
        if !self.args.is_empty() {
            writeln!(log, "sending arguments ({args_length} bytes)")?;
            out.write_all(&self.args)?;
        }
        out.flush()
    }
}

/// Packs the argument strings: each ends with a zero byte, and one more zero
/// byte ends the list.
pub fn arguments<'a>(args: impl IntoIterator<Item = &'a [u8]>) -> Result<Vec<u8>, Error> {
    let mut packed = Vec::new();
    for arg in args {
        packed.extend_from_slice(arg);
        packed.push(0);
        if packed.len() >= MAX_ARGS_LEN {
            return Err(Error::ArgumentsTooLong);
        }
    }
    packed.push(0);
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_arguments() {
        let packed = arguments([&b"a.dol"[..], b"-v"]).unwrap();
        assert_eq!(packed, b"a.dol\0-v\0\0");
        let long = vec![b'x'; 1023];
        assert!(arguments([&long[..1022]]).is_ok());
        assert!(matches!(
            arguments([&long[..]]),
            Err(Error::ArgumentsTooLong)
        ));
    }

    #[test]
    fn sends_compressed_data_and_arguments() {
        let file = vec![7; 100_000];
        let mut log = Vec::new();
        let upload = Upload::new(file.clone(), b"a\0\0".to_vec(), &mut log).unwrap();
        let mut wire = Vec::new();
        upload.send(&mut wire, Blocks::TCP, &mut log).unwrap();
        let packed = zlib6::compress(&file);
        let mut expected = b"HAXX\x00\x05\x00\x03".to_vec();
        expected.extend((packed.len() as u32).to_be_bytes());
        expected.extend(100_000u32.to_be_bytes());
        expected.extend(&packed);
        expected.extend(b"a\0\0");
        assert_eq!(wire, expected);
    }

    #[test]
    fn sends_zip_archives_as_they_are() {
        let file = b"PK\x03\x04data".to_vec();
        let mut log = Vec::new();
        let upload = Upload::new(file.clone(), vec![0], &mut log).unwrap();
        let mut wire = Vec::new();
        upload.send(&mut wire, Blocks::GECKO, &mut log).unwrap();
        assert_eq!(&wire[8..16], [0, 0, 0, 8, 0, 0, 0, 0]);
        assert_eq!(&wire[16..24], file);
        assert_eq!(
            String::from_utf8(log).unwrap(),
            "sending upload request\nsending file size (8 bytes)\nsending data.\n\
             sending arguments (1 bytes)\n"
        );
    }

    #[test]
    fn refuses_data_that_grows() {
        let mut log = Vec::new();
        assert!(matches!(
            Upload::new(b"tiny".to_vec(), vec![0], &mut log),
            Err(Error::Incompressible)
        ));
    }
}
