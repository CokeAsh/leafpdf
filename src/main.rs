mod sidebar;
use sidebar::{Mode,Sidebar};
mod source;
mod png;
mod graphics;
mod layout;
#[cfg_attr(target_os="macos",path="macos.rs")]
#[cfg_attr(windows,path="windows_pdf.rs")]
mod pdf;
#[cfg(windows)]
mod windows_console;
#[cfg(windows)]
use windows_console::Terminal;
#[cfg(unix)]
use std::os::fd::AsRawFd;
mod sixel;
use pdf::Document;
#[cfg(target_os="linux")]
use std::process::{Command, Stdio};
use std::{
    collections::VecDeque, env, fs::{File, OpenOptions}, io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Condvar, Mutex},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const HELP: &str = "t 缩略图  o 大纲  Tab 焦点  Enter 跳转  Esc 关闭  b 省流量  左键拖动  Ctrl+滚轮 缩放  z 滚轮模式  f 适宽/整页  w Windows Terminal  j/k 翻页  gg/G 首/末页  数字+G 跳页  +/- 缩放  方向键/HJKL 平移  / 搜索  ? 帮助  q 退出";
const ZOOM: [f64; 13] = [1.,1.4,2.,2.8,4.,5.6,8.,11.2,16.,22.4,32.,44.8,64.];
const CACHE: usize = 6;
static STOP: AtomicBool = AtomicBool::new(false);

#[repr(C)]
#[derive(Default)]
struct WinSize { rows: u16, cols: u16, xp: u16, yp: u16 }
#[cfg(target_os="linux")]
// Linux generic termios ABI (including x86_64 and aarch64).
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Termios {
    flags: [u32;4], line: u8, cc: [u8;32], speeds: [u32;2],
}
#[cfg(unix)]
#[repr(C)]
struct PollFd { fd:i32, events:i16, revents:i16 }
#[cfg(unix)]
extern "C" {
    #[cfg(target_os="linux")]
    fn tcgetattr(fd:i32, state:*mut Termios) -> i32;
    #[cfg(target_os="linux")]
    fn tcsetattr(fd:i32, action:i32, state:*const Termios) -> i32;
    #[cfg(target_os="linux")]
    fn cfmakeraw(state:*mut Termios);
    fn poll(fds:*mut PollFd, count:PollCount, timeout:i32) -> i32;
    #[cfg(target_os="macos")]
    fn leaf_raw(fd:i32) -> Termios;
    #[cfg(target_os="macos")]
    fn leaf_restore(fd:i32,saved:Termios);
    #[cfg(target_os="macos")]
    fn leaf_size(fd:i32,size:*mut WinSize) -> i32;
    #[cfg(target_os="linux")]
    fn ioctl(fd: i32, request: usize, ...) -> i32;
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}
#[cfg(unix)]
extern "C" fn stop(_: i32) { STOP.store(true, Ordering::Relaxed); }

#[cfg(target_os="macos")]
type Termios = *mut std::ffi::c_void;
#[cfg(target_os="macos")]
type PollCount = u32;
#[cfg(target_os="linux")]
type PollCount = usize;

#[cfg(unix)]
struct Terminal { tty: File, saved: Termios, queued: VecDeque<u8> }

fn cell_pair(w: u16, h: u16) -> Option<(u16, u16)> {
    ((4..=96).contains(&w) && (6..=192).contains(&h)).then_some((w,h))
}

fn cell_reply(bytes: &[u8]) -> Option<(u16, u16)> {
    let response = std::str::from_utf8(bytes).ok()?.strip_prefix("\x1b[6;")?.strip_suffix('t')?;
    let (h,w) = response.split_once(';')?;
    cell_pair(w.parse().ok()?, h.parse().ok()?)
}
impl Terminal {
    #[cfg(unix)]
    fn open() -> Result<Self> {
        let tty = OpenOptions::new().read(true).write(true).open("/dev/tty")
            .map_err(|_| "No interactive terminal. For a remote command use ssh -t.")?;
        let fd = tty.as_raw_fd();
        #[cfg(target_os="macos")]
        let saved = unsafe { leaf_raw(fd) };
        #[cfg(target_os="macos")]
        if saved.is_null() { return Err(io::Error::last_os_error().into()); }
        #[cfg(target_os="linux")]
        let saved = {
        let mut saved = Termios::default();
        if unsafe { tcgetattr(fd,&mut saved) } != 0 { return Err(io::Error::last_os_error().into()); }
        let mut raw = saved;
        unsafe { cfmakeraw(&mut raw); }
        raw.cc[5] = 2; // VTIME: wake every 200 ms to detect resizing.
        raw.cc[6] = 0; // VMIN
        if unsafe { tcsetattr(fd,0,&raw) } != 0 { return Err(io::Error::last_os_error().into()); }
        saved
        };
        let mut t = Self { saved, tty, queued: VecDeque::new() };
        t.tty.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1002h\x1b[?1006h")?;
        unsafe { signal(1, stop); signal(15, stop); }
        Ok(t)
    }
    #[cfg(unix)]
    fn size(&self) -> WinSize {
        let mut s = WinSize::default();
        #[cfg(target_os="macos")]
        let rc = unsafe { leaf_size(self.tty.as_raw_fd(), &mut s) };
        #[cfg(target_os="linux")]
        let rc = unsafe { ioctl(self.tty.as_raw_fd(), 0x5413, &mut s as *mut WinSize) };
        if rc == 0
            && s.cols > 0 && s.rows > 0 { s }
        else { WinSize { cols:80, rows:24, ..WinSize::default() } }
    }
    fn cell_size(&mut self, size: &WinSize, probe: bool) -> Result<(u16,u16)> {
        if let Some((w,h)) = env::var("LEAFPDF_CELL").ok().and_then(|s| {
            let (w,h) = s.split_once('x')?;
            cell_pair(w.parse().ok()?, h.parse().ok()?)
        }) { return Ok((w,h)); }
        // The PTY may report physical font pixels while the client uses
        // a virtual Sixel grid. Ask the client even when ioctl has pixels.
        let fallback = cell_pair(size.xp / size.cols, size.yp / size.rows);
        if probe {
            self.tty.write_all(b"\x1b[16t")?;
            // Only wait briefly for local replies. Slow SSH replies are handled
            // as events and correct the initial size without blocking startup.
            let mut buf = Vec::with_capacity(32);
            while buf.len() < 64 {
                let Some(b) = self.read_timeout(2)? else { break };
                buf.push(b);
                if b == b't' {
                    if let Some(i) = buf.iter().rposition(|b| *b == 27) {
                        if let Some(pair) = cell_reply(&buf[i..]) {
                            self.queued.extend(&buf[..i]);
                            return Ok(pair);
                        }
                    }
                }
            }
            self.queued.extend(buf);
        }
        Ok(fallback.unwrap_or((10,20)))
    }
    #[cfg(unix)]
    fn read_timeout(&mut self,ms:i32) -> Result<Option<u8>> {
        let mut fd = PollFd { fd:self.tty.as_raw_fd(), events:1, revents:0 };
        if unsafe { poll(&mut fd,1,ms) } > 0 { self.read_byte() } else { Ok(None) }
    }
    fn byte(&mut self) -> Result<Option<u8>> {
        if let Some(b) = self.queued.pop_front() { return Ok(Some(b)); }
        self.read_byte()
    }
    #[cfg(unix)]
    fn read_byte(&mut self) -> Result<Option<u8>> {
        let mut b = [0];
        match self.tty.read(&mut b) {
            Ok(1) => Ok(Some(b[0])),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn status(&mut self, rows: u16, cols: u16, msg: &str) -> Result<()> {
        let mut width = 0usize;
        let visible: String = msg.chars().take_while(|c| {
            width += if c.is_ascii() { 1 } else { 2 };
            width < cols as usize
        }).collect();
        let line = format!("\x1b[{rows};1H\x1b[7m{visible}\x1b[0m\x1b[K\x1b[?2026l");
        self.tty.write_all(line.as_bytes())?;
        Ok(())
    }
}
#[cfg(unix)]
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.tty.write_all(b"\x1b[?2026l\x1b[?1006l\x1b[?1002l\x1b[0m\x1b[?25h\x1b[?1049l");
        #[cfg(target_os="macos")]
        unsafe { leaf_restore(self.tty.as_raw_fd(),self.saved); }
        #[cfg(target_os="linux")]
        unsafe { tcsetattr(self.tty.as_raw_fd(),0,&self.saved); }
    }
}

#[cfg(target_os="linux")]
fn extract_text(file: &Path) -> Result<String> {
    // Pass the opened file to the child, including anonymous stdin copies.
    let out = Command::new("pdftotext").env("LC_ALL", "C")
        .args(["-layout","-","-"]).stdin(Stdio::from(File::open(file)?)).output()
        .map_err(|e| format!("pdftotext: {e}. Install poppler-utils."))?;
    if !out.status.success() {
        let err: String = String::from_utf8_lossy(&out.stderr).chars().filter(|c| !c.is_control()).take(280).collect();
        return Err(format!("pdftotext: {err}").into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame { inset:u16, page: usize, cols: u16, rows: u16, zoom: u8, x: usize, y: usize, fit_width: bool, compact: bool, cell_w: u16, cell_h: u16 }

// SGR mouse coordinates are one-based character cells.
#[derive(Debug, PartialEq)]
enum Mouse {
    Press(u16,u16),
    Move(u16,u16),
    Release(u16,u16),
    Wheel(u8,u16,u16),
}

fn mouse(seq: &[u8]) -> Option<Mouse> {
    let s = std::str::from_utf8(seq).ok()?.strip_prefix("\x1b[<")?;
    let mut fields = s.strip_suffix(['M','m'])?.split(';');
    let button = fields.next()?.parse::<u8>().ok()?;
    let col = fields.next()?.parse::<u16>().ok()?;
    let row = fields.next()?.parse::<u16>().ok()?;
    if fields.next().is_some() || col == 0 || row == 0 { return None; }
    match (button, s.ends_with('m')) {
        (0,false) => Some(Mouse::Press(col,row)),
        (32,false) => Some(Mouse::Move(col,row)),
        (0|4|8|16,true) => Some(Mouse::Release(col,row)),
        (64|65|80|81,false) => Some(Mouse::Wheel(button,col,row)),
        _ => None,
    }
}

impl Terminal {
    #[cfg(unix)]
    fn read_pending(&mut self) -> Result<()> {
        let mut fd = PollFd { fd:self.tty.as_raw_fd(), events:1, revents:0 };
        if unsafe { poll(&mut fd,1,0) } > 0 {
            let mut buf = [0;4096];
            let n = self.tty.read(&mut buf)?;
            self.queued.extend(&buf[..n]);
        }
        Ok(())
    }
    // Merge only identical, already queued commands. Never delay a
    // single input or consume a pointer change, release or direction reversal.
    fn repeats(&mut self, command:&[u8]) -> Result<usize> {
        self.read_pending()?;
        let mut n = 1;
        while self.queued.make_contiguous().starts_with(command) {
            self.queued.drain(..command.len());
            n += 1;
        }
        Ok(n)
    }
    fn zoom_steps(&mut self, command:&[u8]) -> Result<u8> {
        Ok(self.repeats(command)?.min(ZOOM.len()) as u8)
    }
    fn latest_motion(&mut self, mut col:u16, mut row:u16) -> Result<(u16,u16)> {
        self.read_pending()?;
        while self.queued.front() == Some(&27) {
            let bytes = self.queued.make_contiguous();
            let Some(end) = bytes.iter().take(32).position(|&b| b == b'M') else { break };
            let Some(Mouse::Move(x,y)) = mouse(&bytes[..=end]) else { break };
            (col,row) = (x,y);
            self.queued.drain(..=end);
        }
        Ok((col,row))
    }
}

impl Frame {
    fn drag_to(&mut self, full:(usize,usize), origin:(u16,u16,usize,usize), col:u16, row:u16) {
        // Measure from the press to avoid accumulating rounding errors.
        let axis = |extent:usize, viewport:usize, cell:u16, pos:usize, start:u16, end:u16| {
            if extent <= viewport { return pos; }
            let delta = (start as f64-end as f64)*cell as f64;
            (pos as f64+delta*10000./(extent-viewport) as f64).round().clamp(0.,10000.) as usize
        };
        self.x = axis(full.0,(self.cols as usize*self.cell_w as usize).min(8192),self.cell_w,origin.2,origin.0,col);
        self.y = axis(full.1,((self.rows-1) as usize*self.cell_h as usize).min(4320),self.cell_h,origin.3,origin.1,row);
    }

    fn zoom_at(&mut self, full:(usize,usize), col:u16, row:u16, inward:bool, steps:u8) {
        let next = if inward { (self.zoom+steps).min(ZOOM.len() as u8-1) }
                   else { self.zoom.saturating_sub(steps) };
        if next == self.zoom { return; }
        let factor = ZOOM[next as usize] / ZOOM[self.zoom as usize];
        // Transform the page point under the pointer, then solve for the
        // new scroll offset that puts it back at the same terminal cell.
        let anchor = |extent:usize, viewport:usize, cell:u16, pos:usize, cursor:u16, center:bool| {
            let offset = extent.saturating_sub(viewport) as f64 * pos as f64 / 10000.;
            let margin = if center {
                viewport.saturating_sub(extent)/(2*cell as usize)*cell as usize
            } else { 0 };
            let pixel = (cursor as f64-0.5)*cell as f64;
            let point = (offset+pixel-margin as f64).clamp(0.,extent as f64);
            let overflow = extent as f64*factor - viewport as f64;
            if overflow <= 0. { return if center { 5000 } else { 0 }; }
            ((point*factor-pixel)*10000./overflow).round().clamp(0.,10000.) as usize
        };
        self.x = anchor(full.0,(self.cols as usize*self.cell_w as usize).min(8192),self.cell_w,self.x,col,true);
        self.y = anchor(full.1,((self.rows-1) as usize*self.cell_h as usize).min(4320),self.cell_h,self.y,row,false);
        self.zoom = next;
    }
}

// The opaque page replaces its entire rectangle. Erase only cells that
// would retain old pixels, including a partially covered last cell.
#[derive(Clone, Copy)]
struct Area { left:usize, width:usize, height:usize }

impl Area {
    fn clear_margins(self, old:Self, f:Frame, out:&mut Vec<u8>) {
        let cw = f.cell_w as usize;
        let ch = f.cell_h as usize;
        let old_right = old.left + old.width.div_ceil(cw);
        let right = self.left + self.width/cw;
        let trim_right = (self.left-1)*cw+self.width < (old.left-1)*cw+old.width;
        if self.left > old.left || trim_right {
            for row in 1..=self.height.min(old.height).div_ceil(ch) {
                if self.left > old.left {
                    write!(out,"\x1b[{row};{}H\x1b[{}X",old.left,self.left-old.left).unwrap();
                }
                if trim_right {
                    write!(out,"\x1b[{row};{right}H\x1b[{}X",old_right-right).unwrap();
                }
            }
        }
        if self.height < old.height {
            for row in (self.height/ch+1)..=old.height.div_ceil(ch) {
                if f.inset == 0 { write!(out,"\x1b[{row};1H\x1b[2K").unwrap(); }
                else { write!(out,"\x1b[{row};{}H\x1b[K",f.inset+1).unwrap(); }
            }
        }
    }
}

struct Rendered {
    area: Area,
    full: (usize,usize),
    bytes: Vec<u8>,
    scroll_step: usize,
    pan_step: usize,
}

fn render(doc: &Document, f: Frame, format: &str) -> Result<Rendered> {
    let mut page = doc.draw(f)?;
    page.left += usize::from(f.inset);
    // Store the step with the raster so cached pages scroll by the same amount.
    let scroll_step = page.scroll_step;
    let pan_step = page.pan_step;
    let full = page.full;
    let area = Area { left:page.left, width:page.width, height:page.height };
    if format != "symbols" {
        let bytes = if format == "sixels" {
            sixel::encode(page.pixels(), page.width, page.height, page.left, 1, f.compact)
        } else { graphics::inline(&page,f,format,1,std::process::id())? };
        return Ok(Rendered { area, bytes, scroll_step, pan_step, full });
    }
    #[cfg(not(target_os="linux"))]
    let bytes = graphics::symbols(&page,f);
    #[cfg(target_os="linux")]
    let bytes = {
    let viewport = format!("{}x{}", f.cols, f.rows-1);
    let image = page.png(false)?;
    let mut encoder = Command::new("chafa");
    encoder.args(["-f",format,"--probe=off","--polite=on","--view-size",&viewport,
        "-s",&viewport,"--align","mid,top","--scale","max"]);
    let mut child = encoder.arg("-")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().ok_or("No renderer input")?;
    // Drain stdout while supplying the PNG so neither pipe can deadlock.
    let feed = std::thread::spawn(move || input.write_all(&image));
    let out = child.wait_with_output()?;
    let sent = feed.join().map_err(|_| "Render worker failed")?;
    // Older Chafa versions lack the viewport options. Keep the page visible
    // using the same in-process renderer as the other platforms.
    if !out.status.success() {
        let bytes = graphics::symbols(&page,f);
        return Ok(Rendered { area, bytes, scroll_step, pan_step, full });
    }
    sent?;
    let mut bytes = Vec::new();
    for (i,line) in out.stdout.split(|&b| b==b'\n').take((f.rows-1) as usize).enumerate() {
        write!(bytes,"\x1b[{};{}H",i+1,f.inset+1)?;
        bytes.extend_from_slice(line);
    }
    bytes
    };
    Ok(Rendered { area, bytes, scroll_step, pan_step, full })
}

// Only one speculative render runs. A new request replaces stale queued work;
// foreground rendering doesn't wait on a prefetch for a different page.
#[derive(Default)]
struct PrefetchState {
    queued: Option<Frame>,
    active: Option<Frame>,
    ready: Option<(Frame, Rendered)>,
    done: bool,
}
struct Prefetch(Arc<(Mutex<PrefetchState>, Condvar)>, Option<std::thread::JoinHandle<()>>);
impl Prefetch {
    fn start(file: PathBuf, format: String) -> Self {
        let shared = Arc::new((Mutex::new(PrefetchState::default()), Condvar::new()));
        let worker = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            let (lock, cv) = &*worker;
            let mut doc = None;
            loop {
                let mut state = cv.wait_while(lock.lock().unwrap(), |s| !s.done && s.queued.is_none()).unwrap();
                if state.done { break; }
                let frame = state.queued.take().unwrap();
                state.active = Some(frame);
                drop(state);
                if doc.is_none() { doc = Document::open(&file).ok(); }
                let rendered = doc.as_ref().and_then(|d| render(d, frame, &format).ok());
                let mut state = lock.lock().unwrap();
                state.active = None;
                if let Some(bytes) = rendered { state.ready = Some((frame, bytes)); }
                cv.notify_all();
            }
        });
        Self(shared, Some(handle))
    }
    fn get(&self, frame: Frame) -> Option<Rendered> {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        // Removing the queued request avoids starting it while foreground renders it.
        if s.queued == Some(frame) { s.queued = None; }
        if s.active == Some(frame) {
            s = cv.wait_while(s, |s| s.active == Some(frame)).unwrap();
        }
        if s.ready.as_ref().is_some_and(|(f,_)| *f == frame) {
            s.ready.take().map(|(_,bytes)| bytes)
        } else { None }
    }
    fn schedule(&self, frame: Frame) {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        if s.active != Some(frame) && !s.ready.as_ref().is_some_and(|(f,_)| *f == frame) {
            s.queued = Some(frame);
            cv.notify_one();
        }
    }
}
impl Drop for Prefetch {
    fn drop(&mut self) {
        let (lock,cv) = &*self.0;
        lock.lock().unwrap().done = true;
        cv.notify_one();
        // Finish native rendering before process-wide library teardown.
        if let Some(handle) = self.1.take() { let _ = handle.join(); }
    }
}

fn hits(text: &str, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() { return vec![]; }
    text.split('\x0c').enumerate().filter_map(|(i,p)| {
        p.to_lowercase().contains(&query).then_some(i+1)
    }).collect()
}

fn main_view(file: &Path, format: &str, compact:bool) -> Result<()> {
    let doc = Document::open(file)?;
    let count = doc.count();
    if count == 0 { return Err("No PDF pages".into()); }
    let mut t = Terminal::open()?;
    let mut f = Frame { inset:0, page:1, cols:0, rows:0, zoom:0, x:5000, y:0, fit_width:false, compact, cell_w:10, cell_h:20 };
    let mut side = Sidebar::default();
    let mut fit_override = None;
    let mut scroll_step = 0;
    let mut pan_step = 0;
    let mut windows_grid = false;
    let mut wheel_zoom = false;
    let mut drag = None;
    let mut full = (0,0);
    let mut last_size = None;
    let mut shown: Option<Frame> = None;
    let mut previous_area = None;
    let mut prefix = Vec::new();
    let mut cache: VecDeque<(Frame, Rendered)> = VecDeque::new();
    let prefetch = Prefetch::start(file.to_path_buf(), format.to_string());
    let mut backwards = false;
    let mut digits = None::<usize>;
    let mut g = false;
    let mut query = None::<Vec<u8>>;
    let mut search_pages = Vec::new();
    let mut search_text = None::<String>;
    let mut notice = String::new();
    let mut needs_status = true;

    while !STOP.load(Ordering::Relaxed) {
        let size = t.size();
        let geometry = (size.cols,size.rows,size.xp,size.yp);
        if last_size != Some(geometry) {
            drag = None;
            last_size = Some(geometry);
            (f.cols, f.rows) = (size.cols,size.rows);
            (f.cell_w, f.cell_h) = if windows_grid { (10,20) }
                else { t.cell_size(&size, format != "symbols")? };
        }
        f.inset = side.layout(size.cols,size.rows,f.page,count);
        f.cols = size.cols-f.inset;
        let fit_width = fit_override.unwrap_or(f.cols <= 80 || f.rows <= 24
            || u32::from(f.rows-1)*u32::from(f.cell_h) <= 700);
        if f.fit_width != fit_width {
            f.fit_width = fit_width;
            f.y = 0;
        }
        let changed = shown != Some(f);
        if changed {
            if f.rows >= 2 {
                let frame = if let Some(i) = cache.iter().position(|(k,_)| *k == f) {
                    cache.remove(i).unwrap()
                } else if let Some(bytes) = prefetch.get(f) { (f, bytes) }
                else { (f, render(&doc, f, format)?) };
                prefix.clear();
                prefix.extend_from_slice(b"\x1b[?2026h");
                let same_grid = shown.is_some_and(|p|
                    (p.cols,p.rows,p.cell_w,p.cell_h,p.inset) == (f.cols,f.rows,f.cell_w,f.cell_h,f.inset));
                if !same_grid || format == "symbols" {
                    side.clear_images(&mut prefix);
                    side.dirty = true;
                }
                match previous_area {
                    Some(_) if same_grid && format == "kitty" => (),
                    Some(old) if same_grid && format != "symbols" =>
                        frame.1.area.clear_margins(old,f,&mut prefix),
                    _ => prefix.extend_from_slice(b"\x1b[H\x1b[2J"),
                }
                previous_area = Some(frame.1.area);
                t.tty.write_all(&prefix)?;
                scroll_step = frame.1.scroll_step;
                pan_step = frame.1.pan_step;
                full = frame.1.full;
                t.tty.write_all(&frame.1.bytes)?;
                cache.push_front(frame);
                cache.truncate(CACHE);
                let next = if backwards { f.page.checked_sub(1).filter(|p| *p > 0) }
                    else { f.page.checked_add(1).filter(|p| *p <= count) };
                if let Some(page) = next {
                    let next = Frame { page, y:0, ..f };
                    if f.zoom == 0 && !cache.iter().any(|(k,_)| *k == next) { prefetch.schedule(next); }
                }
            } else {
                previous_area = None;
                t.tty.write_all(b"\x1b[?2026h\x1b[H\x1b[2J")?;
            }
            shown = Some(f); needs_status = true;
        }
        if side.dirty {
            let mut panel = Vec::new();
            side.draw(&doc,f,format,&mut panel)?;
            if !changed { t.tty.write_all(b"\x1b[?2026h")?; }
            t.tty.write_all(&panel)?;
            needs_status = true;
        } else if needs_status && !changed { t.tty.write_all(b"\x1b[?2026h")?; }
        if needs_status {
            let status = if let Some(q) = &query { format!("/{}", String::from_utf8_lossy(q)) }
                else if !notice.is_empty() { notice.clone() }
                else if side.focused { format!(" {}/{}  j/k select  Enter jump  Tab focus  Esc close",f.page,count) }
                else {
                    let mode = if f.fit_width { "width" } else { "page" };
                    let grid = if windows_grid { "WT" } else { format };
                    let quality = if f.compact { " SSH" } else { "" };
                    format!(" {}/{}  zoom {}  {}x  f:{}  {} {}x{}{quality}  t/o ? q",
                        f.page, count, f.zoom+1, ZOOM[f.zoom as usize], mode, grid, f.cell_w, f.cell_h)
                };
            t.status(f.rows, size.cols, &status)?;
            needs_status = false;
        }
        let Some(key) = t.byte()? else { continue; };
        if key == 27 {
            let mut seq = vec![27];
            while seq.len() < 32 {
                let Some(b) = t.byte()? else { break };
                seq.push(b);
                if (seq.len() == 2 && b != b'[') || (seq.len() == 3 && b != b'6' && b != b'<')
                    || (seq.len() > 3 && !b.is_ascii_digit() && b != b';') { break; }
            }
            if seq.starts_with(b"\x1b[<") {
                if query.is_some() { continue; }
                let Some(event) = mouse(&seq) else { continue };
                let (button,col,row) = match event {
                    Mouse::Press(col,row) if col <= f.inset => {
                        drag = None;
                        notice.clear();
                        if row == 1 {
                            if col >= f.inset-1 { side.toggle(Mode::Closed,&doc,f.page); }
                            else { side.switch(&doc,f.page); }
                        } else if let Some(page) = side.pick(row) {
                            backwards = page < f.page;
                            f.page = page; f.y = 0; f.x = 5000;
                        }
                        continue;
                    }
                    Mouse::Wheel(button,col,_) if col <= f.inset => {
                        side.move_by(if button&1==0 { -1 } else { 1 });
                        continue;
                    }
                    Mouse::Press(col,row) => {
                        if side.focused { side.focused=false; side.dirty=true; }
                        let col = col-f.inset;
                        drag = (col <= f.cols && row < f.rows).then_some((col,row,f.x,f.y));
                        continue;
                    }
                    Mouse::Move(col,row) | Mouse::Release(col,row) => {
                        let Some(origin) = drag else { continue };
                        let (col,row) = if matches!(event, Mouse::Release(..)) {
                            drag = None;
                            (col,row)
                        } else { t.latest_motion(col,row)? };
                        f.drag_to(full,origin,col.saturating_sub(f.inset).clamp(1,f.cols),row.min(f.rows-1));
                        continue;
                    }
                    Mouse::Wheel(button,col,row) => (button,col-f.inset,row),
                };
                drag = None;
                if col == 0 || col > f.cols || row == 0 || row >= f.rows { continue; }
                let up = button & 1 == 0;
                if button & 16 != 0 || wheel_zoom {
                    f.zoom_at(full,col,row,up,t.zoom_steps(&seq)?);
                } else if up {
                    if scroll_step > 0 && f.y > 0 { f.y = f.y.saturating_sub(scroll_step); }
                    else if f.page > 1 { f.page -= 1; f.y = 10000; backwards = true; }
                } else if scroll_step > 0 && f.y < 10000 {
                    f.y = (f.y+scroll_step).min(10000);
                } else if f.page < count {
                    f.page += 1; f.y = 0; backwards = false;
                }
                notice.clear();
                digits = None;
                g = false;
                needs_status = true;
                continue;
            }
            if let Some(pair) = cell_reply(&seq) {
                drag = None;
                if !windows_grid { (f.cell_w,f.cell_h) = pair; }
                continue;
            }
            for &b in seq[1..].iter().rev() { t.queued.push_front(b); }
        }
        drag = None;
        if key == 3 || key == 4 { break; }
        if let Some(q) = query.as_mut() {
            match key {
                27 => { query = None; notice.clear(); }
                b'\r' | b'\n' => {
                    let q = String::from_utf8_lossy(q).to_string();
                    query = None;
                    if search_text.is_none() {
                        #[cfg(not(target_os="linux"))]
                        { search_text = Some(doc.text()); }
                        #[cfg(target_os="linux")]
                        { search_text = Some(extract_text(file)?); }
                    }
                    search_pages = hits(search_text.as_deref().unwrap_or(""), &q);
                    if let Some(page) = search_pages.iter().copied().find(|p| *p >= f.page)
                        .or_else(|| search_pages.first().copied()) { f.page = page; f.y = 0; }
                    notice = format!("{} matched page(s)  n/N  ?  q", search_pages.len());
                }
                8 | 127 => {
                    if let Some(byte) = q.pop() {
                        if byte & 0xc0 == 0x80 {
                            while q.last().is_some_and(|b| b & 0xc0 == 0x80) { q.pop(); }
                            q.pop();
                        }
                    }
                }
                32..=255 if q.len() < 256 => q.push(key),
                _ => {}
            }
            needs_status = true; continue;
        }
        if matches!(key,b't' | b'o' | b'\t') {
            notice.clear(); digits = None; g = false;
            if size.cols < 30 || size.rows < 6 {
                notice = "Need 30x6".into();
            } else if key == b'\t' && f.inset>0 {
                side.focused = !side.focused; side.dirty = true;
            } else {
                side.toggle(if key==b'o' { Mode::Outline } else { Mode::Pages },&doc,f.page);
            }
            needs_status = true;
            continue;
        }
        if f.inset>0 && key==27 && t.queued.front()!=Some(&b'[') {
            side.toggle(Mode::Closed,&doc,f.page);
            notice.clear();
            continue;
        }
        if side.focused {
            notice.clear();
            match key {
                b'j' => { side.move_by(1); continue; }
                b'k' => { side.move_by(-1); continue; }
                b'\r' | b'\n' => {
                    if let Some(page) = side.jump() {
                        backwards = page < f.page;
                        f.page=page; f.y=0; f.x=5000;
                    } else { notice="No internal destination".into(); }
                    continue;
                }
                27 => {
                    if t.byte()? == Some(b'[') {
                        match t.byte()? {
                            Some(b'A') => side.move_by(-1),
                            Some(b'B') => side.move_by(1),
                            Some(b'C' | b'D') => side.switch(&doc,f.page),
                            _ => {}
                        }
                    }
                    continue;
                }
                _ => { side.focused=false; side.dirty=true; }
            }
        }
        if key.is_ascii_digit() {
            digits = Some(digits.unwrap_or(0).saturating_mul(10).saturating_add(usize::from(key-b'0')));
            g = false; notice = format!("{} G", digits.unwrap());
            needs_status = true; continue;
        }
        let last_number = digits.take();
        notice.clear();
        let was = f.page;
        match key {
            b'q' => break,
            b'j' | b' ' | b'k' => {
                let steps = if f.compact { t.repeats(&[key])? } else { 1 };
                if key == b'k' { f.page = f.page.saturating_sub(steps).max(1); }
                else { f.page = (f.page+steps).min(count); }
            }
            b'g' if g => f.page = 1,
            b'g' => { g = true; continue; }
            b'G' => f.page = last_number.unwrap_or(count).clamp(1,count),
            b'+' => f.zoom = (f.zoom+t.zoom_steps(b"+")?).min(ZOOM.len() as u8-1),
            b'-' => f.zoom = f.zoom.saturating_sub(t.zoom_steps(b"-")?),
            b'z' => {
                wheel_zoom = !wheel_zoom;
                notice = if wheel_zoom { "Wheel: zoom" } else { "Wheel: scroll" }.into();
            }
            b'b' if format != "symbols" => f.compact = !f.compact,
            b'w' if format == "sixels" => {
                windows_grid = !windows_grid;
                last_size = None;
            }
            b'f' => { fit_override = Some(!f.fit_width); f.zoom=0; f.x=5000; f.y=0; }
            b'=' => { fit_override = None; f.zoom=0; f.x=5000; f.y=0; }
            b'H' | b'h' if pan_step > 0 => f.x = f.x.saturating_sub(pan_step),
            b'L' | b'l' if pan_step > 0 => f.x = (f.x+pan_step).min(10000),
            b'K' if scroll_step > 0 => f.y = f.y.saturating_sub(scroll_step),
            b'J' if scroll_step > 0 => f.y = (f.y+scroll_step).min(10000),
            b'/' => query = Some(Vec::new()),
            b'n' | b'N' => {
                let next = if key == b'n' { search_pages.iter().find(|p| **p > f.page).or(search_pages.first()) }
                else { search_pages.iter().rev().find(|p| **p < f.page).or(search_pages.last()) };
                if let Some(p) = next { f.page = *p; }
            }
            b'?' => notice = HELP.into(),
            // Consume a common CSI arrow without accidentally interpreting its bytes as commands.
            27 => if t.byte()? == Some(b'[') {
                match t.byte()? {
                    Some(b'A') if scroll_step > 0 => f.y = f.y.saturating_sub(scroll_step),
                    Some(b'B') if scroll_step > 0 => f.y = (f.y+scroll_step).min(10000),
                    Some(b'C') if pan_step > 0 => f.x = (f.x+pan_step).min(10000),
                    Some(b'D') if pan_step > 0 => f.x = f.x.saturating_sub(pan_step),
                    Some(b'A') => f.page = f.page.saturating_sub(1).max(1),
                    Some(b'B') => f.page = (f.page+1).min(count),
                    _ => {}
                }
            },
            _ => {}
        }
        if was != f.page { backwards = f.page < was; f.y = 0; }
        g = false; needs_status = true;
    }
    if format == "kitty" {
        let mut remove = Vec::new();
        side.clear_images(&mut remove);
        t.tty.write_all(&remove)?;
        write!(t.tty,"\x1b_Ga=d,d=I,i={},q=2;\x1b\\",std::process::id())?;
    }
    Ok(())
}

const USAGE: &str = "leafpdf [-P PORT] FILE.pdf | [user@]host:path.pdf | -";
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut compact = ["SSH_TTY","SSH_CONNECTION","SSH_CLIENT"].iter()
        .any(|name| env::var_os(name).is_some_and(|v| !v.is_empty()));
    let mut protocol = env::var("LEAFPDF_PROTOCOL").unwrap_or_else(|_| "auto".into());
    let mut file = None;
    let mut port = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{USAGE}\n  leafpdf report.pdf\n  leafpdf work:report.pdf\n\nOptions: --ssh | --full-quality, --protocol auto|kitty|iterm2|sixel|symbols\n{HELP}");
                return Ok(());
            }
            Some("--licenses") => { print!("{}", include_str!("../licenses/libdeflate.txt")); return Ok(()); }
            Some("-V" | "--version") => { println!("leafpdf 0.1.5"); return Ok(()); }
            Some("-P" | "--port") => {
                port = Some(args.next().and_then(|s| s.to_str()?.parse::<std::num::NonZeroU16>().ok())
                    .ok_or("Expected SSH port 1-65535 after -P")?);
            }
            Some("--ssh") => compact = true,
            Some("--full-quality") => compact = false,
            Some("--symbols") => protocol = "symbols".into(),
            Some("--kitty" | "--rex") => protocol = "kitty".into(),
            Some("--iterm2") => protocol = "iterm2".into(),
            Some("--sixel") => protocol = "sixel".into(),
            Some("--protocol") => protocol = args.next().and_then(|s| s.into_string().ok())
                .ok_or("Missing protocol")?,
            Some(s) if s.starts_with("--protocol=") => protocol = s[11..].into(),
            Some("--") => { file = args.next().map(PathBuf::from); break; }
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return Err("Pass one PDF path; use --help for usage".into()),
        }
    }
    let format = graphics::select(&protocol)?;
    let source = source::Source::open(file.ok_or(USAGE)?, port)?;
    let file = source.path();
    if !file.is_file() { return Err("The path is not a regular file".into()); }
    main_view(&file, format, compact && format != "symbols")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mouse_anchor_stays_under_pointer() {
        let mut f = Frame { inset:0, page:1, cols:100, rows:36, zoom:0, x:5000, y:0,
            fit_width:true, compact:false, cell_w:10, cell_h:20 };
        f.zoom_at((1000,1400),26,11,true,1);
        assert_eq!(f.x,2550);
        assert_eq!(f.y,667);
        assert_eq!(mouse(b"\x1b[<80;26;11M"),Some(Mouse::Wheel(80,26,11)));
        assert_eq!(mouse(b"\x1b[<0;26;11m"),Some(Mouse::Release(26,11)));
    }
    #[test]
    fn drag_tracks_pointer_and_clamps_at_page_edges() {
        let mut f = Frame { inset:0, page:1, cols:100, rows:36, zoom:2, x:5000, y:5000,
            fit_width:true, compact:false, cell_w:10, cell_h:20 };
        let origin = (50,18,f.x,f.y);
        f.drag_to((2000,1700),origin,60,8);
        assert_eq!((f.x,f.y),(4000,7000));
        f.drag_to((1200,800),origin,100,1);
        assert_eq!((f.x,f.y),(0,10000));
        f.drag_to((2000,1700),origin,50,18);
        assert_eq!((f.x,f.y),(5000,5000));
    }
    #[test]
    fn erase_only_exposed_margins() {
        let f = Frame { inset:0, page:1, cols:10, rows:5, zoom:0, x:5000, y:0,
            fit_width:false, compact:false, cell_w:10, cell_h:20 };
        let big = Area { left:1, width:100, height:80 };
        let small = Area { left:3, width:55, height:39 };
        let mut out = Vec::new();
        big.clear_margins(small,f,&mut out);
        small.clear_margins(small,f,&mut out);
        assert!(out.is_empty());
        small.clear_margins(big,f,&mut out);
        assert_eq!(out,b"\x1b[1;1H\x1b[2X\x1b[1;8H\x1b[3X\x1b[2;1H\x1b[2X\x1b[2;8H\x1b[3X\x1b[2;1H\x1b[2K\x1b[3;1H\x1b[2K\x1b[4;1H\x1b[2K");
    }
    #[test]
    fn parses_terminal_cell_reports() {
        assert_eq!(cell_reply(b"\x1b[6;27;14t"), Some((14,27)));
        assert_eq!(cell_reply(b"\x1b[4;900;1600t"), None);
        assert_eq!(cell_reply(b"\x1b[6;0;14t"), None);
    }
    #[test]
    fn text_search_returns_one_based_pages_not_duplicate_occurrences() {
        assert_eq!(hits("Rust RUST\x0cignored\x0cRust again", " rust "), vec![1,3]);
        assert!(hits("hello", " ").is_empty());
        assert_eq!(hits("甲\x0c乙", "乙"), vec![2]);
    }
}

#[cfg(all(test,any(windows,target_os="macos")))]
#[test]
fn native_pdf() {
    let Some(path) = env::var_os("LEAFPDF_FIXTURE") else { return };
    let doc = Document::open(Path::new(&path)).unwrap();
    assert_eq!(doc.count(),3);
    let mut f = Frame { inset:0,page:1,cols:104,rows:38,zoom:4,x:5000,y:0,
        fit_width:false,compact:false,cell_w:14,cell_h:27 };
    let a = doc.draw(f).unwrap();
    f.y = a.scroll_step;
    let b = doc.draw(f).unwrap();
    for page in [&a,&b] {
        let ink = page.pixels().chunks(page.width).map(|row| row.iter().filter(|p| **p & 0xffffff != 0xffffff).count()).collect::<Vec<_>>();
        println!("page {:?}, viewport {}x{}, ink {:?}..{:?}",page.full,page.width,page.height,ink.iter().position(|&n|n>0),ink.iter().rposition(|&n|n>0));
    }
    assert!(a.pixels() != b.pixels());
    assert!(a.png(false).unwrap().len() > 100);
    assert_eq!(hits(&doc.text(),"charlie"),[3]);
    let outline = doc.outline();
    assert_eq!(outline.len(),3);
    assert_eq!(outline[1].page,Some(2));
}
