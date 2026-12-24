// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2008 dhewg

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::ExitCode;

use wiiload::{Blocks, TCP_PORT, Upload, VERSION, arguments, describe};

const VARIABLE: &str = "WIILOAD";

fn usage(program: &OsStr) -> ExitCode {
    let program = Path::new(program).display();
    let (export, gecko) = if cfg!(windows) {
        ("set", "COM4")
    } else if cfg!(target_os = "macos") {
        ("export", "/dev/tty.usbserial-GECKUSB0")
    } else {
        ("export", "/dev/ttyUSB0")
    };
    eprint!(
        "set the environment variable {VARIABLE} to a valid destination.\n\n\
         examples:\n\
         \tusbgecko mode:\n\
         \t\t{export} {VARIABLE}={gecko}\n\n\
         \ttcp mode:\n\
         \t\t{export} {VARIABLE}=tcp:wii\n\
         \t\t{export} {VARIABLE}=tcp:192.168.0.30\n\n\
         usage:\n\
         \t{program} <filename> <application arguments>\n\n"
    );
    ExitCode::FAILURE
}

fn read_file(path: &OsStr) -> Result<Vec<u8>, String> {
    let file = File::open(path)
        .map_err(|error| format!("error opening the file: {}", describe(&error)))?;
    let failed = |error| format!("error reading the file: {}", describe(&error));
    let size = file.metadata().map_err(failed)?.len();
    if size > u64::from(u32::MAX) {
        return Err("the file is too large".into());
    }
    let mut data = Vec::new();
    // Bounded, as a device or a growing file has no end.
    file.take(size).read_to_end(&mut data).map_err(failed)?;
    Ok(data)
}

fn resolve(host: &str) -> Result<SocketAddrV4, String> {
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        return Ok(SocketAddrV4::new(address, TCP_PORT));
    }
    println!("resolving {host}");
    (host, TCP_PORT)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| {
            addresses.find_map(|address| match address {
                SocketAddr::V4(address) => Some(address),
                SocketAddr::V6(_) => None,
            })
        })
        .ok_or_else(|| "error resolving hostname: Unknown host".into())
}

fn send_tcp(upload: &Upload, host: &str) -> Result<(), String> {
    let address = resolve(host)?;
    println!("connecting to {}:{}", address.ip(), address.port());
    let mut stream = TcpStream::connect(address)
        .map_err(|error| format!("error connecting: {}", describe(&error)))?;
    upload
        .send(&mut stream, Blocks::TCP, &mut io::stdout())
        .map_err(|error| format!("send failed: {}", describe(&error)))
}

#[cfg(unix)]
fn send_gecko(upload: &Upload, device: &str) -> Result<(), String> {
    let mut gecko = wiiload::gecko::Gecko::open(device).map_err(|error| {
        format!(
            "gecko_open: {}\nunable to open the device '{device}'",
            describe(&error)
        )
    })?;
    upload
        .send(&mut gecko, Blocks::GECKO, &mut io::stdout())
        .map_err(|error| format!("error sending data: {}", describe(&error)))
}

#[cfg(not(unix))]
fn send_gecko(_: &Upload, _: &str) -> Result<(), String> {
    Err("USB Gecko devices are not supported on this system, use tcp:<host>".into())
}

fn main() -> ExitCode {
    let [major, minor, patch] = VERSION;
    println!("wiiload v{major}.{minor}.{patch}\ncoded by dhewg\n");
    let args: Vec<OsString> = env::args_os().collect();
    let program = args.first().cloned().unwrap_or_default();
    let (Some(file), Some(destination)) = (args.get(1), env::var_os(VARIABLE)) else {
        return usage(&program);
    };
    let destination = destination.to_string_lossy();

    let upload = read_file(file).and_then(|data| {
        // Without arguments the program gets its file name, with arguments
        // only those.
        let packed = if args.len() == 2 {
            let name = Path::new(file).file_name().unwrap_or(file);
            arguments([name.as_encoded_bytes()])
        } else {
            arguments(args[2..].iter().map(|arg| arg.as_encoded_bytes()))
        };
        Upload::new(data, packed.map_err(|e| e.to_string())?, &mut io::stdout())
            .map_err(|e| e.to_string())
    });
    let upload = match upload {
        Ok(upload) => upload,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    let sent = if let Some(host) = destination.strip_prefix("tcp:") {
        if host.is_empty() {
            return usage(&program);
        }
        send_tcp(&upload, host)
    } else {
        if !Path::new(destination.as_ref()).exists() {
            return usage(&program);
        }
        send_gecko(&upload, &destination)
    };
    let code = match sent {
        Ok(()) => {
            println!("done.");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            println!("transfer failed.");
            ExitCode::FAILURE
        }
    };
    let _ = io::stdout().flush();
    code
}
