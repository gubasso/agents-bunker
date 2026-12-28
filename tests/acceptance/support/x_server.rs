//! A stand-in X server, which a real client accepts as one.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::thread;

use super::process::LIMIT;

/// Starts an X server on an abstract socket, which each jail reaches with the
/// network of the host. It accepts each client, or none.
pub fn x_server(number: u32, open: bool) {
    let name = format!("/tmp/.X11-unix/X{number}");
    let address = SocketAddr::from_abstract_name(name).expect("a name");
    let listener = UnixListener::bind_addr(&address).expect("the display is free");
    thread::spawn(move || {
        while let Ok((client, _)) = listener.accept() {
            // A client can stay for a while, and it can go at any time.
            thread::spawn(move || serve(client, open));
        }
    });
}

/// Tells whether an X server of this host, other than `number`, accepts a client
/// with no permission.
pub fn another_is_open(number: u32) -> bool {
    let sockets = fs::read_to_string("/proc/net/unix").expect("the sockets");
    let own = format!("/tmp/.X11-unix/X{number}");
    let names: BTreeSet<&str> = sockets
        .lines()
        .filter_map(|line| Some(line.split_once('@')?.1))
        .filter(|name| name.starts_with("/tmp/.X11-unix/X") && *name != own)
        .collect();
    let local = names.into_iter().any(|name| {
        let address = SocketAddr::from_abstract_name(name).expect("a name");
        UnixStream::connect_addr(&address).is_ok_and(|server| {
            let limit = server.set_read_timeout(Some(LIMIT));
            limit.is_ok() && accepts(server)
        })
    });
    // A server can also listen on a port of its own.
    local
        || (6000..6064).any(|port| {
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok_and(|server| {
                let limit = server.set_read_timeout(Some(LIMIT));
                limit.is_ok() && accepts(server)
            })
        })
}

/// Opens a display with no authorization. The first byte of the answer is 1 when
/// the server accepts the client.
fn accepts(mut server: impl Read + Write) -> bool {
    let mut answer = [0];
    server
        .write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        .and_then(|()| server.read_exact(&mut answer))
        .is_ok()
        && answer == [1]
}

/// The byte order that a client picks for each number.
#[derive(Clone, Copy)]
struct Order {
    big: bool,
}

impl Order {
    const fn two(self, value: u16) -> [u8; 2] {
        if self.big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    const fn four(self, value: u32) -> [u8; 4] {
        if self.big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    const fn read(self, bytes: [u8; 2]) -> u16 {
        if self.big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }
    }
}

/// Reads `count` bytes that the server does not need.
fn skip(client: &mut UnixStream, count: usize) -> io::Result<()> {
    client.read_exact(&mut vec![0; count])
}

fn serve(mut client: UnixStream, open: bool) -> io::Result<()> {
    let mut hello = [0; 12];
    client.read_exact(&mut hello)?;
    let order = Order {
        big: hello[0] == b'B',
    };
    // The name and the data of the authorization, each up to a multiple of 4.
    for size in [[hello[6], hello[7]], [hello[8], hello[9]]] {
        skip(
            &mut client,
            usize::from(order.read(size)).next_multiple_of(4),
        )?;
    }
    if !open {
        let mut answer = vec![0, 22];
        answer.extend([11, 0, 6].map(|value| order.two(value)).concat());
        answer.extend(b"No protocol specified\n\0\0");
        return client.write_all(&answer);
    }

    let setup = setup(order);
    let mut answer = vec![1, 0];
    let words = u16::try_from(setup.len() / 4).expect("a short setup");
    answer.extend([11, 0, words].map(|value| order.two(value)).concat());
    answer.extend(setup);
    client.write_all(&answer)?;
    for sequence in (0..=u16::MAX).cycle().skip(1) {
        let mut head = [0; 4];
        client.read_exact(&mut head)?;
        // The length counts the head too, in units of 4 bytes.
        let words = usize::from(order.read([head[2], head[3]]));
        skip(&mut client, words.saturating_sub(1) * 4)?;
        if let Some(more) = answer_size(head[0]) {
            let mut answer = vec![1, 0];
            answer.extend(order.two(sequence));
            answer.extend(order.four(more));
            answer.resize(32 + 4 * more as usize, 0);
            client.write_all(&answer)?;
        }
    }
    Ok(())
}

/// The size of the answer to a request, in units of 4 bytes after the first 32
/// bytes, or nothing for a request with no answer. Each answer holds zeros: no
/// extension, no property, and no window.
const fn answer_size(request: u8) -> Option<u32> {
    match request {
        3 => Some(3),
        44 => Some(2),
        47 => Some(7),
        103 => Some(5),
        14..=17
        | 20
        | 21
        | 23
        | 26
        | 31
        | 38..=40
        | 43
        | 48..=50
        | 52
        | 73
        | 83..=87
        | 91
        | 92
        | 97..=99
        | 101
        | 106
        | 108
        | 110
        | 116..=119 => Some(0),
        _ => None,
    }
}

/// The description of a display with one format and one screen.
fn setup(order: Order) -> Vec<u8> {
    const VENDOR: &[u8; 8] = b"stand-in";
    const VISUAL: u32 = 0x21;
    let two = |values: &[u16]| values.iter().flat_map(|&value| order.two(value)).collect();
    let four = |values: &[u32]| values.iter().flat_map(|&value| order.four(value)).collect();
    let parts: [Vec<u8>; 14] = [
        // The release, the ids that the client can use, and the motion buffer.
        four(&[1, 0x0020_0000, 0x001f_ffff, 0]),
        // The size of the vendor, and the longest request.
        two(&[8, u16::MAX]),
        // One screen, one format, the order of images, and the key codes.
        vec![1, 1, 0, 0, 32, 32, 8, 255],
        four(&[0]),
        VENDOR.to_vec(),
        // The format: the depth, the bits of a pixel, and the bits of a line.
        vec![24, 32, 32, 0, 0, 0, 0, 0],
        // The screen: the root window, the color map, white, black, and events.
        four(&[0x100, 0x20, 0x00ff_ffff, 0, 0]),
        // The size in pixels and in millimeters, and the number of color maps.
        two(&[640, 480, 170, 127, 1, 1]),
        four(&[VISUAL]),
        // No backing store, the depth of the root window, and one depth.
        vec![0, 0, 24, 1],
        // The depth with one visual.
        [vec![24, 0], two(&[1]), vec![0; 4]].concat(),
        // The visual: true color with 8 bits for each color.
        [four(&[VISUAL]), vec![4, 8], two(&[256])].concat(),
        four(&[0x00ff_0000, 0x0000_ff00, 0x0000_00ff]),
        vec![0; 4],
    ];
    parts.concat()
}
