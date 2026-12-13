use crate::{graphics, pdf::{Bookmark,Document}, sixel, Frame, Result};
use std::io::Write;

#[derive(Clone,Copy,PartialEq,Eq,Default)]
pub enum Mode { #[default] Closed, Pages, Outline }

#[derive(Default)]
pub struct Sidebar {
    mode: Mode,
    outline: Option<Vec<Bookmark>>,
    selected: usize,
    first: usize,
    count: usize,
    step: usize,
    slots: usize,
    active: usize,
    pub dirty: bool,
    pub focused: bool,
    kitty_slots: usize,
    painted: Option<(Mode,usize,u16,u16,u16,u16,bool)>,
}

impl Sidebar {
    pub fn toggle(&mut self, mode: Mode, doc:&Document, page:usize) {
        self.mode = if self.mode == mode { Mode::Closed } else { mode };
        if self.mode == Mode::Outline && self.outline.is_none() {
            self.outline = Some(doc.outline());
        }
        self.first = 0;
        self.active = 0;
        self.focused = self.mode != Mode::Closed;
        self.sync(page);
        self.dirty = true;
    }
    fn entries(&self) -> &[Bookmark] {
        if self.mode == Mode::Outline { self.outline.as_deref().unwrap_or_default() }
        else { &[] }
    }
    fn sync(&mut self,page:usize) {
        self.active = page;
        self.selected = if self.entries().is_empty() { page-1 } else {
            self.entries().iter().enumerate()
                .filter(|(_,b)| b.page.is_some_and(|n| n<=page))
                .max_by_key(|(_,b)| b.page).map_or(0,|(i,_)|i)
        };
        self.dirty = true;
    }
    pub fn layout(&mut self,cols:u16,rows:u16,page:usize,count:usize) -> u16 {
        if self.mode == Mode::Closed || cols < 30 || rows < 6 {
            self.focused = false;
            return 0;
        }
        if self.active != page { self.sync(page); }
        self.count = if self.entries().is_empty() { count } else { self.entries().len() };
        let height = rows as usize - 3;
        self.step = if self.mode == Mode::Pages { height.min(10) } else { 1 };
        self.slots = (height/self.step).min(64);
        let end = self.first+self.slots;
        if self.selected < self.first { self.first = self.selected; }
        else if self.selected >= end { self.first = self.selected+1-self.slots; }
        self.first = self.first.min(self.count.saturating_sub(self.slots));
        if self.mode == Mode::Pages { (cols/4).clamp(14,23) }
        else { (cols/3).clamp(15,40) }
    }
    pub fn move_by(&mut self, delta:isize) {
        self.selected = self.selected.saturating_add_signed(delta).min(self.count.saturating_sub(1));
        self.focused = true;
        self.dirty = true;
    }
    pub fn pick(&mut self,row:u16) -> Option<usize> {
        let slot = (row as usize).checked_sub(3)?/self.step;
        if slot >= self.slots || self.first+slot >= self.count { return None; }
        self.selected = self.first+slot;
        self.jump()
    }
    pub fn jump(&mut self) -> Option<usize> {
        self.dirty = true;
        let page = if self.entries().is_empty() { Some(self.selected+1) }
                   else { self.entries()[self.selected].page };
        if let Some(page) = page {
            self.focused = false;
            self.active = page;
        }
        page
    }
    pub fn switch(&mut self, doc:&Document, page:usize) {
        self.toggle(if self.mode == Mode::Pages { Mode::Outline } else { Mode::Pages },doc,page);
    }
    pub fn clear_images(&mut self, out:&mut Vec<u8>) {
        for i in 0..self.kitty_slots {
            write!(out,"\x1b_Ga=d,d=I,i={},q=2;\x1b\\",thumb_id(i)).unwrap();
        }
        self.kitty_slots = 0;
        self.painted = None;
    }
    pub fn draw(&mut self, doc:&Document, f:Frame, format:&str, out:&mut Vec<u8>) -> Result<()> {
        self.dirty = false;
        let width = f.inset as usize;
        if width == 0 { self.clear_images(out); return Ok(()); }
        let key = (self.mode,self.first,f.inset,f.rows,f.cell_w,f.cell_h,f.compact);
        let repaint = self.painted != Some(key);
        if repaint {
            self.clear_images(out);
            for row in 1..f.rows {
                write!(out,"\x1b[{row};1H\x1b[{width}X\x1b[{row};{width}H\x1b[38;5;240m│\x1b[0m")?;
            }
            self.painted = Some(key);
        }
        let header = if self.mode == Mode::Pages { "Pages" } else { "Outline" };
        let color = if self.focused { "1;30;46" } else { "1;36" };
        write!(out,"\x1b[1;1H\x1b[{color}m {header} \x1b[0m\x1b[1;{}Hx",width-1)?;
        let label = if self.mode == Mode::Outline && self.entries().is_empty() { "No bookmarks".into() }
                    else { format!("{}/{}",self.selected+1,self.count) };
        write!(out,"\x1b[2;1H\x1b[{}X {}",width-1,clip(&label,width-2))?;
        for slot in 0..self.slots.min(self.count-self.first) {
            let i = self.first+slot;
            let row = 3+slot*self.step;
            let entry = self.entries().get(i);
            let dest = entry.map_or(Some(i+1),|b| b.page);
            let active = dest == Some(f.page);
            let style = if i == self.selected && self.focused { "30;46" }
                        else if active { "1;36" } else { "0" };
            let mark = if active { "*" } else { " " };
            let title = if let Some(b) = entry {
                let number = b.page.map_or_else(|| "-".into(),|n| n.to_string());
                format!("{mark}{number} {}{}", "  ".repeat(b.depth.min(width/6)), b.title)
            } else { format!("{mark}Page {}",i+1) };
            write!(out,"\x1b[{row};1H\x1b[{}X\x1b[{style}m{}\x1b[0m",width-1,clip(&title,width-1))?;
            if self.mode != Mode::Pages || !repaint { continue; }
            let thumb = Frame { page:i+1, cols:f.inset-2, rows:self.step as u16, inset:0,
                fit_width:false, zoom:0, x:5000, y:0, ..f };
            let Ok(mut image) = doc.draw(thumb) else { continue };
            image.left += 1;
            let top = row+1;
            match format {
                "sixels" => out.extend(sixel::encode(image.pixels(),image.width,image.height,image.left,top,f.compact)),
                "symbols" => {
                    // Average luminance over each character cell.
                    let cw = f.cell_w as usize;
                    let ch = f.cell_h as usize;
                    for (y,band) in image.pixels().chunks(ch*image.width).enumerate() {
                        write!(out,"\x1b[{};{}H",top+y,image.left)?;
                        for x in (0..image.width).step_by(cw) {
                            let n = cw.min(image.width-x);
                            let sum:usize = band.chunks_exact(image.width).map(|r|
                                r[x..x+n].iter().map(|p| (p & 255) as usize).sum::<usize>()).sum();
                            let shade = sum/(n*(band.len()/image.width));
                            write!(out,"\x1b[48;5;{}m ",232+shade*23/255)?;
                        }
                        out.extend_from_slice(b"\x1b[0m");
                    }
                }
                _ => {
                    out.extend(graphics::inline(&image,thumb,format,top,thumb_id(slot))?);
                    if format == "kitty" { self.kitty_slots = slot+1; }
                }
            }
        }
        Ok(())
    }
}

fn thumb_id(slot:usize) -> u32 { std::process::id()+1+slot as u32 }
fn clip(s:&str, max:usize) -> String {
    let mut used = 0;
    s.chars().take_while(|c| { used += if c.is_ascii() { 1 } else { 2 }; used<=max }).collect()
}
