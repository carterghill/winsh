//! Streaming Kitty graphics subset. Only accept bytes supplied by the
//! application. A terminal escape must never cause a file or URL to be opened.
use super::{Parser, Responses, Screen};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::VecDeque, io::Cursor};

const MAX_PACKET: usize = 8192;
const MAX_PNG: usize = 16 * 1024 * 1024;
const MAX_CACHE: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Graphics {
    escape: bool,
    // Follow CSI 2 J / CSI 3 J across arbitrary read boundaries.
    erase: u8,
    packet: Option<Vec<u8>>,
    transfer: Option<(Command, Vec<u8>)>,
    images: VecDeque<Image>,
}

pub(crate) struct Image {
    id: u32,
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
    placement: Option<Placement>,
}

#[derive(Clone, Copy)]
pub(crate) struct Placement {
    pub row: i32,
    pub column: i32,
    pub columns: i32,
    pub rows: i32,
    alternate: bool,
}

#[derive(Default)]
struct Command {
    action: u8,
    id: u32,
    columns: u16,
    rows: u16,
    more: bool,
    stationary: bool,
    delete: u8,
    png: bool,
    quiet: u8,
}

impl Command {
    fn parse(header: &[u8]) -> Option<Self> {
        let mut cmd = Self::default();
        for field in std::str::from_utf8(header)
            .ok()?
            .split(',')
            .filter(|s| !s.is_empty())
        {
            let (key, value) = field.split_once('=')?;
            match key {
                "a" => cmd.action = *value.as_bytes().first()?,
                "i" => cmd.id = value.parse().ok()?,
                "c" => cmd.columns = value.parse().ok()?,
                "r" => cmd.rows = value.parse().ok()?,
                "f" => cmd.png = value == "100",
                "m" => cmd.more = value == "1",
                "C" => cmd.stationary = value == "1",
                "d" => cmd.delete = *value.as_bytes().first()?,
                "q" => cmd.quiet = value.parse().ok()?,
                "t" if value != "d" => return None,
                "o" | "U" => return None,
                _ => {}
            }
        }
        Some(cmd)
    }
}

impl Graphics {
    // vt100 discards APC strings. Split out ESC _ G ... ESC \ before
    // parsing text, including when both delimiters straddle pipe reads.
    pub(super) fn process(&mut self, parser: &mut Parser<Responses>, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.escape {
                self.escape = false;
                if let Some(packet) = self.packet.take() {
                    if bytes[0] == b'\\' {
                        if packet.first() == Some(&b'G') && packet.len() <= MAX_PACKET {
                            self.command(parser, &packet[1..]);
                        } else {
                            self.transfer = None;
                        }
                        bytes = &bytes[1..];
                        continue;
                    }
                    self.transfer = None;
                }
                if bytes[0] == b'_' {
                    self.erase = 0;
                    self.packet = Some(Vec::new());
                    bytes = &bytes[1..];
                    continue;
                }
                // vt100 consumes RIS without invoking the escape callback.
                if bytes[0] == b'c' {
                    parser.callbacks_mut().keyboard = Default::default();
                }
                parser.process(b"\x1b");
                self.erase = 1;
            }
            let n = bytes.iter().position(|&b| b == 27).unwrap_or(bytes.len());
            let part = &bytes[..n];
            if let Some(packet) = &mut self.packet {
                let count = (MAX_PACKET + 1 - packet.len()).min(n);
                packet.extend_from_slice(&part[..count]);
            } else if !part.is_empty() {
                self.text(parser, part);
            }
            self.escape = n < bytes.len();
            bytes = &bytes[n + usize::from(self.escape)..];
        }
    }

    fn text(&mut self, parser: &mut Parser<Responses>, bytes: &[u8]) {
        if self.images.is_empty() {
            parser.process(bytes);
            return;
        }
        let alternate = parser.screen().alternate_screen();
        let mut clear = false;
        for &byte in bytes {
            self.erase = match (self.erase, byte) {
                (1, b'[') => 2,
                (2, b'2' | b'3') => 3,
                (3, b'J') | (1, b'c') => {
                    clear = true;
                    0
                }
                _ => 0,
            };
            if self.erase == 0 {
                break;
            }
        }
        let before = history(parser.screen_mut());
        parser.process(bytes);
        let switched = parser.screen().alternate_screen() != alternate;
        let scroll = if switched {
            0
        } else {
            (history(parser.screen_mut()) - before).max(0)
        };
        for image in &mut self.images {
            if let Some(p) = &mut image.placement
                && p.alternate == alternate
            {
                p.row -= scroll;
                if (switched && alternate)
                    || clear
                    || p.row + p.rows < -(super::SCROLLBACK_LINES as i32)
                {
                    image.placement = None;
                }
            }
        }
    }

    fn command(&mut self, parser: &mut Parser<Responses>, packet: &[u8]) {
        let mut split = packet.splitn(2, |&b| b == b';');
        let Some(cmd) = Command::parse(split.next().unwrap()) else {
            self.transfer = None;
            return;
        };
        let payload = split.next().unwrap_or_default();
        if cmd.action == b'd' {
            let kind = cmd.delete.to_ascii_lowercase();
            self.images.retain_mut(|img| {
                if matches!(kind, 0 | b'a') || (kind == b'i' && img.id == cmd.id) {
                    img.placement = None;
                    return !cmd.delete.is_ascii_uppercase();
                }
                true
            });
            return;
        }
        if cmd.action == b'p' {
            if let Some(index) = self.images.iter().position(|img| img.id == cmd.id) {
                let mut img = self.images.remove(index).unwrap();
                img.place(parser, &cmd, self);
                self.images.push_back(img);
            }
            return;
        }
        let (cmd, mut data) = match self.transfer.take() {
            Some((mut prev, data)) if cmd.action == 0 && !cmd.png => {
                prev.more = cmd.more;
                (prev, data)
            }
            _ => (cmd, Vec::new()),
        };
        if !matches!(cmd.action, 0 | b't' | b'T' | b'q')
            || data.len() + payload.len() > MAX_PNG * 4 / 3
        {
            return;
        }
        data.extend_from_slice(payload);
        if cmd.more {
            self.transfer = Some((cmd, data));
            return;
        }
        if cmd.action != b'q' {
            if !cmd.png {
                return;
            }
            let Ok(bytes) = STANDARD.decode(data) else {
                return;
            };
            let Some(mut image) = Image::decode(cmd.id, bytes) else {
                return;
            };
            if cmd.action == b'T' {
                image.place(parser, &cmd, self);
            }
            self.images.retain(|i| i.id != cmd.id || cmd.id == 0);
            let mut used =
                self.images.iter().map(|i| i.pixels.len()).sum::<usize>() + image.pixels.len();
            while used > MAX_CACHE || self.images.len() >= 64 {
                used -= self.images.pop_front().unwrap().pixels.len();
            }
            self.images.push_back(image);
        }
        if cmd.id != 0 && cmd.quiet == 0 {
            parser
                .callbacks_mut()
                .bytes
                .extend_from_slice(format!("\x1b_Gi={};OK\x1b\\", cmd.id).as_bytes());
        }
    }

    pub(crate) fn visible<'a>(
        &'a self,
        screen: &'a Screen,
    ) -> impl Iterator<Item = (&'a Image, Placement)> {
        self.images.iter().filter_map(|image| {
            let mut p = image.placement?;
            p.row += screen.scrollback() as i32;
            (p.alternate == screen.alternate_screen()
                && p.row + p.rows > 0
                && p.row < i32::from(screen.size().0))
            .then_some((image, p))
        })
    }
}

fn history(screen: &mut Screen) -> i32 {
    let saved = screen.scrollback();
    screen.set_scrollback(super::SCROLLBACK_LINES);
    let count = screen.scrollback();
    screen.set_scrollback(saved);
    count as i32
}

impl Image {
    fn place(&mut self, parser: &mut Parser<Responses>, cmd: &Command, graphics: &mut Graphics) {
        let screen = parser.screen();
        let (row, col) = screen.cursor_position();
        let columns = if cmd.columns == 0 {
            (self.width + 7) / 8
        } else {
            i32::from(cmd.columns)
        };
        let rows = if cmd.rows == 0 {
            (columns * self.height / (2 * self.width)).max(1)
        } else {
            i32::from(cmd.rows)
        };
        if rows > 1000 || columns > 2000 {
            return;
        }
        let mut p = Placement {
            row: i32::from(row),
            column: i32::from(col),
            rows,
            columns,
            alternate: screen.alternate_screen(),
        };
        if !cmd.stationary {
            let bottom = i32::from(screen.size().0) - 1;
            let lines = rows - 1;
            let move_by = columns.min(i32::from(screen.size().1));
            p.row -= (p.row + lines - bottom).max(0);
            graphics.text(parser, &vec![b'\n'; lines as usize]);
            parser.process(format!("\x1b[{move_by}C").as_bytes());
        }
        self.placement = Some(p);
    }

    fn decode(id: u32, bytes: Vec<u8>) -> Option<Self> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_limits(png::Limits {
            bytes: 32 * 1024 * 1024,
        });
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let (w, h) = reader.info().size();
        if w > 8192 || h > 8192 || w * h > 8_388_608 {
            return None;
        }
        let mut data = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut data).ok()?;
        let mut pixels = Vec::with_capacity(info.width as usize * info.height as usize * 4);
        for p in data[..info.buffer_size()].chunks_exact(info.color_type.samples()) {
            let (r, g, b, a) = match *p {
                [r, g, b, a] => (r, g, b, a),
                [r, g, b] => (r, g, b, 255),
                [v, a] => (v, v, v, a),
                [v] => (v, v, v, 255),
                _ => return None,
            };
            let mix = |c: u8, bg: u16| {
                ((u16::from(c) * u16::from(a) + bg * (255 - u16::from(a)) + 127) / 255) as u8
            };
            pixels.extend_from_slice(&[mix(b, 29), mix(g, 23), mix(r, 20), 0]);
        }
        Some(Self {
            id,
            width: info.width as i32,
            height: info.height as i32,
            pixels,
            placement: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Terminal;

    pub(crate) fn packet() -> String {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[12, 34, 56, 255, 1, 2, 3, 0])
            .unwrap();
        let data = STANDARD.encode(png);
        let (a, b) = data.split_at(36);
        format!("\x1b_Ga=T,t=d,f=100,c=8,r=2,q=2,i=49408,m=1,C=1;{a}\x1b\\\x1b_Gm=0,q=2;{b}\x1b\\")
    }

    #[test]
    fn chunks_cursor_scroll_delete_and_replace() {
        let mut term = Terminal::new(5, 50);
        let data = format!("before\x1b7\x1b[3;4H{}\x1b8 after", packet());
        for b in data.as_bytes() {
            assert!(term.process(&[*b]).is_empty());
        }
        assert_eq!(term.screen().contents().trim(), "before after");
        let (img, p) = term.graphics.visible(term.screen()).next().unwrap();
        assert_eq!((p.column, p.row, p.columns, p.rows), (3, 2, 8, 2));
        assert_eq!(img.pixels, [56, 34, 12, 0, 29, 23, 20, 0]);
        term.process(b"\x1b[5;1H\r\n");
        assert_eq!(
            term.graphics.visible(term.screen()).next().unwrap().1.row,
            1
        );
        term.scroll(1);
        assert_eq!(
            term.graphics.visible(term.screen()).next().unwrap().1.row,
            2
        );
        term.scroll(-1);
        term.process(b"\x1b_Ga=d,d=i,i=49408,q=2;\x1b\\");
        assert_eq!(term.graphics.visible(term.screen()).count(), 0);
        term.process(b"\x1b[1;2H\x1b_Ga=p,i=49408,c=8,r=2,C=1,q=2;\x1b\\");
        assert_eq!(
            term.graphics
                .visible(term.screen())
                .next()
                .unwrap()
                .1
                .column,
            1
        );
        term.process(b"\x1b[2");
        term.process(b"J");
        assert_eq!(term.graphics.visible(term.screen()).count(), 0);
        term.process(b"\x1b_Ga=d,d=I,i=49408,q=2;\x1b\\");
        assert!(term.graphics.images.is_empty());
    }

    #[test]
    fn invalid_or_external_packets_do_not_leak_text() {
        let mut term = Terminal::new(8, 40);
        term.process(b"one\x1b_Ga=T,t=f,f=100;Zm9v\x1b\\two\x1b_Ga=T,f=100;bad!\x1b\\");
        term.process(b"\x1b_Ga=T,f=100;");
        term.process(&vec![b'A'; MAX_PACKET + 1]);
        term.process(b"\x1b\\three");
        assert!(term.graphics.images.is_empty());
        assert_eq!(term.screen().contents().trim(), "onetwothree");
        term.process(packet().as_bytes());
        assert_eq!(term.graphics.images.len(), 1);
    }

    #[test]
    #[ignore = "ConPTY child for the graphics transport test"]
    fn graphics_child() {
        assert_eq!(std::env::var("TERM_PROGRAM").unwrap(), "winsh-kitty");
        println!("\x1b[2J\x1b[2;3H{}done", packet());
        std::thread::sleep(std::time::Duration::from_secs(5));
    }

    #[test]
    fn png_survives_windows_console_transport() {
        use std::{
            sync::{Arc, Mutex},
            time::{Duration, Instant},
        };
        let term = Arc::new(Mutex::new(Terminal::new(20, 80)));
        let args = [
            "--ignored",
            "--exact",
            "terminal::graphics::tests::graphics_child",
            "--nocapture",
        ]
        .map(Into::into);
        let _session = crate::session::Session::spawn(
            &std::env::current_exe().unwrap(),
            &args,
            20,
            80,
            term.clone(),
        )
        .unwrap();
        let start = Instant::now();
        loop {
            let grid = term.lock().unwrap();
            if grid.screen().contents().contains("done") {
                let (image, p) = grid
                    .graphics
                    .visible(grid.screen())
                    .next()
                    .expect("APC image must reach Winsh intact");
                assert_eq!((p.row, p.column), (1, 2));
                assert_eq!(&image.pixels[..4], [56, 34, 12, 0]);
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(4),
                "{}",
                grid.screen().contents()
            );
            drop(grid);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
