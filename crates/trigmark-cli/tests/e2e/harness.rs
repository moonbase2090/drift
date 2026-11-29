use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(30);

pub const ENTER: &str = "\r";
pub const TAB: &str = "\t";
pub const SHIFT_TAB: &str = "\x1b[Z";
pub const ESC: &str = "\x1b";
pub const SPACE: &str = " ";
pub const UP: &str = "\x1b[A";
pub const DOWN: &str = "\x1b[B";
pub const RIGHT: &str = "\x1b[C";
pub const LEFT: &str = "\x1b[D";
pub const HOME: &str = "\x1b[H";
pub const END: &str = "\x1b[F";
pub const PAGE_UP: &str = "\x1b[5~";
pub const PAGE_DOWN: &str = "\x1b[6~";

const MAX_FRAMES: usize = 4096;
const SYNC_BEGIN: &[u8] = b"\x1b[?2026h";
const SYNC_END: &[u8] = b"\x1b[?2026l";

struct Terminal {
    parser: vt100::Parser,
    shown: Vec<String>,
    painted: vt100::Screen,
    frames: Vec<Vec<String>>,
    pending: Vec<u8>,
    graphics_output: Option<Vec<u8>>,
    open: bool,
    closed: bool,
    raster_sizes: Vec<(u32, u32)>,
    sample_at: Option<(usize, usize)>,
    placed_samples: HashMap<(u16, u16), [u8; 4]>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn held_back(bytes: &[u8]) -> usize {
    (1..SYNC_BEGIN.len())
        .rev()
        .find(|length| {
            bytes.len() >= *length
                && (SYNC_BEGIN.starts_with(&bytes[bytes.len() - length..])
                    || SYNC_END.starts_with(&bytes[bytes.len() - length..]))
        })
        .unwrap_or(0)
}

impl Terminal {
    fn rows(&self) -> Vec<String> {
        let screen = self.parser.screen();
        let (_, columns) = screen.size();
        screen
            .rows(0, columns)
            .map(|row| row.trim_end().to_string())
            .collect()
    }

    fn publish(&mut self) {
        let rows = self.rows();
        self.painted = self.parser.screen().clone();
        if self.frames.last() != Some(&rows) {
            if self.frames.len() == MAX_FRAMES {
                self.frames.remove(0);
            }
            self.frames.push(rows.clone());
        }
        self.shown = rows;
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        loop {
            let begin = find(&self.pending, SYNC_BEGIN);
            let end = find(&self.pending, SYNC_END);
            let (at, length, opens) = match (begin, end) {
                (Some(b), Some(e)) if b < e => (b, SYNC_BEGIN.len(), true),
                (Some(b), None) => (b, SYNC_BEGIN.len(), true),
                (_, Some(e)) => (e, SYNC_END.len(), false),
                (None, None) => break,
            };
            let chunk: Vec<u8> = self.pending.drain(..at + length).collect();
            self.parser.process(&chunk);
            self.open = opens;
            if !opens {
                self.publish();
            }
        }
        let keep = held_back(&self.pending);
        let ready = self.pending.len() - keep;
        let chunk: Vec<u8> = self.pending.drain(..ready).collect();
        self.parser.process(&chunk);
        if !self.open {
            self.publish();
        }
    }
}

struct Shared {
    terminal: Mutex<Terminal>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Terminal> {
        self.terminal.lock().unwrap_or_else(|err| err.into_inner())
    }
}

#[derive(Clone)]
pub struct Screen {
    rows: Vec<String>,
}

impl Screen {
    pub fn text(&self) -> String {
        self.rows.join("\n")
    }

    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    pub fn contains(&self, needle: &str) -> bool {
        self.rows.iter().any(|row| row.contains(needle))
    }

    pub fn first(&self) -> &str {
        self.rows.first().map(String::as_str).unwrap_or("")
    }

    pub fn position(&self, needle: &str) -> Option<(u16, u16)> {
        self.rows.iter().enumerate().find_map(|(y, row)| {
            row.find(needle).map(|byte| {
                let column = row[..byte].chars().count();
                (column as u16, y as u16)
            })
        })
    }
}

pub struct Session {
    master: File,
    child: Child,
    shared: Arc<Shared>,
}

pub struct Launch<'a> {
    pub program: &'a str,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub size: (u16, u16),
}

fn set_size(fd: i32, size: (u16, u16)) {
    let winsize = libc::winsize {
        ws_row: size.1,
        ws_col: size.0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        libc::ioctl(fd, libc::TIOCSWINSZ, &winsize);
    }
}

#[derive(Default)]
struct Kitty {
    pending: Vec<u8>,
    answered: bool,
    sample: Option<(u32, usize)>,
    image_samples: HashMap<u32, [u8; 4]>,
}

impl Kitty {
    fn feed(&mut self, input: &[u8], terminal: &mut Terminal, writer: &mut File) {
        self.pending.extend_from_slice(input);
        if !self.answered && find(&self.pending, b"\x1b[c").is_some() {
            writer
                .write_all(b"\x1bP>|kitty(0.36.4)\x1b\\\x1b_Gi=31;OK\x1b\\\x1b[6;20;10t\x1b[?62c")
                .unwrap();
            self.answered = true;
        }
        while let Some(start) = find(&self.pending, b"\x1b_G") {
            terminal.feed(&self.pending[..start]);
            self.pending.drain(..start);
            let Some(end) = find(&self.pending, b"\x1b\\") else {
                return;
            };
            let header = self.pending[3..end].split(|b| *b == b';').next().unwrap();
            let fields = std::str::from_utf8(header).unwrap();
            let number = |key: &str| {
                fields
                    .split(',')
                    .find_map(|f| f.strip_prefix(key)?.parse::<u32>().ok())
            };
            if fields.split(',').any(|f| f == "a=t") {
                if let (Some(w), Some(h)) = (number("s="), number("v=")) {
                    self.sample = terminal.sample_at.and_then(|(x, y)| {
                        (x < w as usize && y < h as usize)
                            .then_some((number("i=")?, (y * w as usize + x) * 4))
                    });
                    terminal.raster_sizes.push((w, h));
                }
            }
            if let Some((id, offset)) = self.sample {
                if let Some(payload) = self.pending[3..end].splitn(2, |b| *b == b';').nth(1) {
                    let bytes = STANDARD.decode(payload).unwrap();
                    if offset >= bytes.len() {
                        self.sample = Some((id, offset - bytes.len()));
                    } else {
                        self.image_samples
                            .insert(id, bytes[offset..offset + 4].try_into().unwrap());
                        self.sample = None;
                    }
                }
            }
            if fields.split(',').any(|f| f == "a=p") {
                if let Some(pixel) = number("i=").and_then(|id| self.image_samples.get(&id)) {
                    let (row, col) = terminal.parser.screen().cursor_position();
                    terminal.placed_samples.insert((col, row), *pixel);
                }
            }
            self.pending.drain(..end + 2);
        }
        let keep = [&b"\x1b"[..], b"\x1b_", b"\x1b["]
            .iter()
            .filter(|suffix| self.pending.ends_with(suffix))
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        let ready = self.pending.len() - keep;
        terminal.feed(&self.pending[..ready]);
        self.pending.drain(..ready);
    }
}

impl Session {
    pub fn start(launch: Launch<'_>) -> Session {
        Self::start_in(launch, Path::new("."))
    }

    pub fn start_in(launch: Launch<'_>, cwd: &Path) -> Session {
        Self::spawn(launch, cwd, None)
    }

    pub fn start_with_piped_stdin(launch: Launch<'_>) -> Session {
        Self::spawn(launch, Path::new("."), Some(Stdio::piped()))
    }

    fn spawn(launch: Launch<'_>, cwd: &Path, stdin: Option<Stdio>) -> Session {
        let mut master = -1;
        let mut slave = -1;
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "openpty failed");
        set_size(master, launch.size);
        let master = unsafe { File::from_raw_fd(master) };
        let slave = unsafe { File::from_raw_fd(slave) };
        let mut command = Command::new(launch.program);
        command.current_dir(cwd).args(&launch.args).env_clear();
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        for (key, value) in &launch.env {
            command.env(key, value);
        }
        command
            .stdin(stdin.unwrap_or_else(|| Stdio::from(slave.try_clone().unwrap())))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave.try_clone().unwrap()));
        let slave_fd = slave.as_raw_fd();
        unsafe {
            command.pre_exec(move || {
                libc::setsid();
                libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let record_graphics = launch
            .env
            .iter()
            .any(|(name, value)| name == "LUNATUI_MODE" && value == "graphite");
        let child = command.spawn().expect("the trigmark binary starts");
        drop(slave);
        let (columns, rows) = launch.size;
        let shared = Arc::new(Shared {
            terminal: Mutex::new(Terminal {
                parser: vt100::Parser::new(rows, columns, 0),
                shown: vec![String::new(); usize::from(rows)],
                painted: vt100::Parser::new(rows, columns, 0).screen().clone(),
                frames: Vec::new(),
                pending: Vec::new(),
                graphics_output: record_graphics.then(Vec::new),
                open: false,
                closed: false,
                raster_sizes: Vec::new(),
                sample_at: None,
                placed_samples: HashMap::new(),
            }),
            changed: Condvar::new(),
        });
        let feed = Arc::clone(&shared);
        let mut reader = master.try_clone().unwrap();
        let mut reply = master.try_clone().unwrap();
        let mut kitty = record_graphics.then(Kitty::default);
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(size) if size > 0 => {
                        let mut terminal = feed.lock();
                        if let Some(output) = &mut terminal.graphics_output {
                            output.extend_from_slice(&buffer[..size]);
                        }
                        if let Some(kitty) = &mut kitty {
                            kitty.feed(&buffer[..size], &mut terminal, &mut reply);
                        } else {
                            terminal.feed(&buffer[..size]);
                        }
                        feed.changed.notify_all();
                    }
                    _ => break,
                }
            }
            let mut terminal = feed.lock();
            terminal.open = false;
            terminal.feed(b"");
            terminal.closed = true;
            drop(terminal);
            feed.changed.notify_all();
        });
        Session {
            master,
            child,
            shared,
        }
    }

    pub fn wait_for_output(&self, needle: &[u8]) -> Vec<u8> {
        let mut offset = 0;
        let mut end = None;
        let (mut guard, _) = self
            .shared
            .changed
            .wait_timeout_while(self.shared.lock(), PATIENCE, |terminal| {
                let bytes = terminal.graphics_output.as_ref().unwrap();
                end = find(&bytes[offset..], needle).map(|at| offset + at + needle.len());
                offset = bytes.len().saturating_sub(needle.len() - 1);
                end.is_none() && !terminal.closed
            })
            .unwrap();
        let end = end.unwrap_or_else(|| {
            panic!(
                "terminal did not emit {:?}",
                String::from_utf8_lossy(needle)
            )
        });
        guard
            .graphics_output
            .as_mut()
            .unwrap()
            .drain(..end)
            .collect()
    }

    pub fn has_raster(&self, size: (u32, u32)) -> bool {
        self.shared.lock().raster_sizes.contains(&size)
    }

    pub fn sample_rasters_at(&self, x: usize, y: usize) {
        self.shared.lock().sample_at = Some((x, y));
    }

    pub fn wait_for_pill_colors(&self, expected: &[((u16, u16), [u8; 4])]) {
        let matches = |t: &Terminal| {
            expected
                .iter()
                .all(|(pos, pixel)| t.placed_samples.get(pos) == Some(pixel))
        };
        let (guard, _) = self
            .shared
            .changed
            .wait_timeout_while(self.shared.lock(), PATIENCE, |t| !matches(t))
            .unwrap();
        assert!(
            matches(&guard),
            "expected {expected:?}, sampled {:?}",
            guard.placed_samples
        );
    }

    pub fn wait_for_raster(&self, size: (u32, u32)) {
        let (guard, _) = self
            .shared
            .changed
            .wait_timeout_while(self.shared.lock(), PATIENCE, |terminal| {
                !terminal.raster_sizes.contains(&size)
            })
            .unwrap();
        assert!(
            guard.raster_sizes.contains(&size),
            "missing raster {size:?}, received {:?}",
            guard.raster_sizes
        );
    }

    pub fn screen(&self) -> Screen {
        Screen {
            rows: self.shared.lock().shown.clone(),
        }
    }

    pub fn wait_for(&self, what: &str, ready: impl Fn(&Screen) -> bool) -> Screen {
        let guard = self.shared.lock();
        let (guard, outcome) = self
            .shared
            .changed
            .wait_timeout_while(guard, PATIENCE, |terminal| {
                !ready(&Screen {
                    rows: terminal.shown.clone(),
                })
            })
            .unwrap_or_else(|err| err.into_inner());
        let screen = Screen {
            rows: guard.shown.clone(),
        };
        assert!(
            !outcome.timed_out(),
            "gave up waiting for {what}; the screen is:\n{}",
            screen.text()
        );
        screen
    }

    pub fn wait_for_colors(
        &self,
        what: &str,
        ready: impl Fn(&vt100::Screen) -> bool,
    ) -> vt100::Screen {
        let guard = self.shared.lock();
        let (guard, outcome) = self
            .shared
            .changed
            .wait_timeout_while(guard, PATIENCE, |terminal| !ready(&terminal.painted))
            .unwrap_or_else(|err| err.into_inner());
        assert!(
            !outcome.timed_out(),
            "gave up waiting for {what}; the screen is:\n{}",
            guard.shown.join("\n")
        );
        guard.painted.clone()
    }

    pub fn wait_for_text(&self, needle: &str) -> Screen {
        self.wait_for(&format!("{needle:?} on the screen"), |screen| {
            screen.contains(needle)
        })
    }

    pub fn mark(&self) -> usize {
        self.shared.lock().frames.len()
    }

    pub fn frames_since(&self, mark: usize) -> Vec<Screen> {
        self.shared
            .lock()
            .frames
            .iter()
            .skip(mark)
            .map(|rows| Screen { rows: rows.clone() })
            .collect()
    }

    pub fn send(&mut self, bytes: &str) {
        let input: &mut dyn Write = match self.child.stdin.as_mut() {
            Some(pipe) => pipe,
            None => &mut self.master,
        };
        input.write_all(bytes.as_bytes()).unwrap();
        input.flush().unwrap();
    }

    pub fn press(&mut self, key: &str) {
        self.send(key);
    }

    pub fn click(&mut self, column: u16, row: u16) {
        self.send(&format!(
            "\x1b[<0;{};{}M\x1b[<0;{};{}m",
            column + 1,
            row + 1,
            column + 1,
            row + 1
        ));
    }

    pub fn double_click_text(&mut self, needle: &str) {
        let screen = self.screen();
        let (column, row) = screen
            .position(needle)
            .unwrap_or_else(|| panic!("{needle:?} is not on the screen:\n{}", screen.text()));
        let one = format!(
            "\x1b[<0;{};{}M\x1b[<0;{};{}m",
            column + 2,
            row + 1,
            column + 2,
            row + 1
        );
        self.send(&format!("{one}{one}"));
    }

    pub fn click_text(&mut self, needle: &str) {
        let screen = self.screen();
        let (column, row) = screen
            .position(needle)
            .unwrap_or_else(|| panic!("{needle:?} is not on the screen:\n{}", screen.text()));
        self.click(column + 1, row);
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        set_size(self.master.as_raw_fd(), (columns, rows));
        self.shared
            .lock()
            .parser
            .screen_mut()
            .set_size(rows, columns);
    }

    pub fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.send(&format!(
            "\x1b[<0;{};{}M\x1b[<32;{};{}M\x1b[<0;{};{}m",
            from.0 + 1,
            from.1 + 1,
            to.0 + 1,
            to.1 + 1,
            to.0 + 1,
            to.1 + 1
        ));
    }

    pub fn wheel_down(&mut self, column: u16, row: u16) {
        self.send(&format!("\x1b[<65;{};{}M", column + 1, row + 1));
    }

    pub fn wheel_up(&mut self, column: u16, row: u16) {
        self.send(&format!("\x1b[<64;{};{}M", column + 1, row + 1));
    }

    pub fn wait_exit(&mut self) -> i32 {
        let guard = self.shared.lock();
        let (guard, outcome) = self
            .shared
            .changed
            .wait_timeout_while(guard, PATIENCE, |terminal| !terminal.closed)
            .unwrap_or_else(|err| err.into_inner());
        let text = guard.shown.join("\n");
        drop(guard);
        assert!(
            !outcome.timed_out(),
            "the program did not exit; the screen is:\n{text}"
        );
        let status = self.child.wait().unwrap();
        status.code().unwrap_or(-1)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
