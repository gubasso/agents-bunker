//! A stand-in X server, which a real client accepts as one.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;

use super::Fixture;

/// Listens as the display 7, on its abstract socket and on its TCP port, and
/// passes each client on to a socket file. Then it runs a command to its end.
const DISPLAY: &str = r#"
import socket, subprocess, sys, threading

def copy(source, target):
    try:
        while data := source.recv(65536):
            target.sendall(data)
        target.shutdown(socket.SHUT_WR)
    except OSError:
        pass

def listen(listener):
    while True:
        client, _ = listener.accept()
        server = socket.socket(socket.AF_UNIX)
        server.connect(sys.argv[1])
        for pair in [(client, server), (server, client)]:
            threading.Thread(target=copy, args=pair, daemon=True).start()

local = socket.socket(socket.AF_UNIX)
local.bind("\0/tmp/.X11-unix/X7")
local.listen()
for listener in [local, socket.create_server(("127.0.0.1", 6007))]:
    threading.Thread(target=listen, args=(listener,), daemon=True).start()
sys.exit(subprocess.run(sys.argv[2:]).returncode)
"#;

/// The arguments that run a command beside an X server, which accepts each
/// client or none. The display has a fixed number, so both need a network of
/// their own.
pub fn beside_x_server(fx: &Fixture, open: bool) -> Vec<String> {
    let path = fx.path(format!("x-{open}"));
    let listener = UnixListener::bind(&path).expect("the socket is new");
    thread::spawn(move || {
        while let Ok((client, _)) = listener.accept() {
            // A client can stay for a while, and it can go at any time.
            thread::spawn(move || serve(client, open));
        }
    });
    let path = path.to_str().expect("a path in UTF-8");
    ["python3", "-c", DISPLAY, path].map(str::to_owned).to_vec()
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
