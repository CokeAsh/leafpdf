use super::*;
use std::{os::windows::io::{AsRawHandle,RawHandle},sync::mpsc,time::Duration};

#[link(name="kernel32")]
extern "system" {
    fn GetConsoleMode(handle:RawHandle, mode:*mut u32) -> i32;
    fn SetConsoleMode(handle:RawHandle, mode:u32) -> i32;
    fn GetConsoleScreenBufferInfo(handle:RawHandle,info:*mut BufferInfo) -> i32;
    fn GetConsoleCP() -> u32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleCP(cp:u32) -> i32;
    fn SetConsoleOutputCP(cp:u32) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct BufferInfo {
    size:[i16;2], cursor:[i16;2], attributes:u16, window:[i16;4], max:[i16;2],
}

pub(super) struct Terminal {
    pub(super) tty:File,
    pub(super) queued:VecDeque<u8>,
    input:File,
    modes:[u32;2],
    pages:[u32;2],
    rx:mpsc::Receiver<io::Result<Vec<u8>>>,
}
impl Terminal {
    pub(super) fn open() -> Result<Self> {
        let console = |name| OpenOptions::new().read(true).write(true).open(name);
        let input = console("CONIN$")?;
        let tty = console("CONOUT$")?;
        let mut reader = input.try_clone()?;
        let (tx,rx) = mpsc::sync_channel(16);
        let mut modes = [0;2];
        let mut t = unsafe {
            if GetConsoleMode(input.as_raw_handle(),&mut modes[0])==0 ||
                GetConsoleMode(tty.as_raw_handle(),&mut modes[1])==0 {
                return Err(io::Error::last_os_error().into());
            }
            let t = Self {input,tty,modes,pages:[GetConsoleCP(),GetConsoleOutputCP()],rx,queued:VecDeque::new()};
            // VT input, extended flags and mouse. Disable quick edit, line,
            // echo and processed input so Ctrl+C and mouse reach the viewer.
            if SetConsoleMode(t.input.as_raw_handle(),(modes[0] & !0x47) | 0x290)==0 ||
                SetConsoleMode(t.tty.as_raw_handle(),modes[1] | 5)==0 ||
                SetConsoleCP(65001)==0 || SetConsoleOutputCP(65001)==0 {
                return Err(io::Error::last_os_error().into());
            }
            t
        };
        t.tty.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1002h\x1b[?1006h")?;
        // Blocking console reads run independently of the resize timer.
        std::thread::spawn(move || loop {
            let mut buf = [0;4096];
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => if tx.send(Ok(buf[..n].to_vec())).is_err() { break; },
                Err(e) => { let _ = tx.send(Err(e)); break; }
            }
        });
        Ok(t)
    }
    pub(super) fn size(&self) -> WinSize {
        let mut info = BufferInfo::default();
        if unsafe { GetConsoleScreenBufferInfo(self.tty.as_raw_handle(),&mut info) }!=0 {
            let [l,t,r,b] = info.window;
            return WinSize {cols:(r-l+1) as u16,rows:(b-t+1) as u16,xp:0,yp:0};
        }
        WinSize {cols:80,rows:24,xp:0,yp:0}
    }
    pub(super) fn read_timeout(&mut self,ms:i32) -> Result<Option<u8>> {
        if let Some(b) = self.queued.pop_front() { return Ok(Some(b)); }
        match self.rx.recv_timeout(Duration::from_millis(ms as u64)) {
            Ok(bytes) => { self.queued.extend(bytes?); Ok(self.queued.pop_front()) }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err("Console input closed".into()),
        }
    }
    pub(super) fn read_byte(&mut self) -> Result<Option<u8>> { self.read_timeout(200) }
    pub(super) fn read_pending(&mut self) -> Result<()> {
        while let Ok(bytes) = self.rx.try_recv() { self.queued.extend(bytes?); }
        Ok(())
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.tty.write_all(b"\x1b[?2026l\x1b[?1006l\x1b[?1002l\x1b[0m\x1b[?25h\x1b[?1049l");
        unsafe {
            SetConsoleMode(self.input.as_raw_handle(),self.modes[0]);
            SetConsoleMode(self.tty.as_raw_handle(),self.modes[1]);
            SetConsoleCP(self.pages[0]);
            SetConsoleOutputCP(self.pages[1]);
        }
    }
}
