// Inline PNG transport. No shared filesystem is required on the client.
use std::{env, io::Write};
use super::{Frame, Result, pdf::Image};

pub fn select(requested:&str) -> Result<&'static str> {
    match requested {
        "auto" => (),
        "kitty" | "rex" => return Ok("kitty"),
        "iterm2" | "iterm" => return Ok("iterm2"),
        "sixel" | "sixels" => return Ok("sixels"),
        "symbols" => return Ok("symbols"),
        _ => return Err("Expected auto, kitty, iterm2, sixel or symbols".into()),
    }
    let term = env::var("TERM").unwrap_or_default().to_ascii_lowercase();
    let program = env::var("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    let has = |name| env::var_os(name).is_some_and(|s| !s.is_empty());
    if matches!(term.as_str(),"xterm-rex"|"xterm-kitty"|"xterm-ghostty")
        || matches!(program.as_str(),"rex"|"ghostty"|"kitty")
        || has("REX_BLOCK") || has("REX_SESSION") || has("KITTY_WINDOW_ID") {
        Ok("kitty")
    } else if matches!(program.as_str(),"iterm.app"|"iterm2"|"wezterm")
        || has("ITERM_SESSION_ID") || has("WEZTERM_PANE") {
        Ok("iterm2")
    } else {
        if program == "apple_terminal" { Ok("symbols") } else { Ok("sixels") }
    }
}

fn base64(data:&[u8], out:&mut Vec<u8>) {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut chunks = data.chunks_exact(3);
    for chunk in &mut chunks {
        let (a,b,c) = (chunk[0] as usize,chunk[1] as usize,chunk[2] as usize);
        out.extend_from_slice(&[
            alphabet[a>>2], alphabet[(a&3)*16+(b>>4)],
            alphabet[(b&15)*4+(c>>6)], alphabet[c&63],
        ]);
    }
    let tail = chunks.remainder();
    if !tail.is_empty() {
        let a = tail[0] as usize;
        let b = tail.get(1).copied().unwrap_or(0) as usize;
        out.extend_from_slice(&[
            alphabet[a>>2], alphabet[(a&3)*16+(b>>4)],
            if tail.len()==2 { alphabet[(b&15)*4] } else { b'=' }, b'=',
        ]);
    }
}

pub fn inline(page:&Image, f:Frame, format:&str, row:usize, id:u32) -> Result<Vec<u8>> {
    let png = page.png(f.compact)?;
    // Reserve for every chunk envelope too. Missing even one can double
    // the allocation retained in the page cache on photo-heavy documents.
    let (chunk_size, envelope) = if format == "kitty" { (3072,13) } else { (750_000,17) };
    let mut out = Vec::with_capacity(png.len().div_ceil(3)*4 + png.len().div_ceil(chunk_size)*envelope + 256);
    let cols = page.width.div_ceil(f.cell_w as usize);
    let rows = page.height.div_ceil(f.cell_h as usize);
    write!(out,"\x1b[{row};{}H",page.left)?;
    if format == "kitty" {
        // Replace our previous image by ID. Quiet mode prevents replies
        // from being interpreted as keystrokes. C=1 keeps the cursor still.
        let mut chunks = png.chunks(chunk_size).peekable();
        let mut first = true;
        while let Some(chunk) = chunks.next() {
            out.extend_from_slice(b"\x1b_G");
            if first {
                write!(out,"a=T,f=100,t=d,i={id},c={cols},r={rows},C=1,")?;
                first = false;
            }
            write!(out,"q=2,m={};",u8::from(chunks.peek().is_some()))?;
            base64(chunk,&mut out);
            out.extend_from_slice(b"\x1b\\");
        }
    } else {
        let args = format!("inline=1;width={cols};height={rows};preserveAspectRatio=1");
        if png.len() <= chunk_size {
            write!(out,"\x1b]1337;File={args}:")?;
            base64(&png,&mut out);
            out.push(7);
        } else {
            write!(out,"\x1b]1337;MultipartFile={args}\x07")?;
            for chunk in png.chunks(chunk_size) {
                out.extend_from_slice(b"\x1b]1337;FilePart=");
                base64(chunk,&mut out);
                out.push(7);
            }
            out.extend_from_slice(b"\x1b]1337;FileEnd\x07");
        }
    }
    Ok(out)
}

// Half-block fallback for terminals without graphics protocols.
pub fn symbols(page:&Image, f:Frame) -> Vec<u8> {
    let mut out = Vec::new();
    let cw = f.cell_w as usize;
    let ch = f.cell_h as usize;
    let pixels = page.pixels();
    for (row,y) in (0..page.height).step_by(ch).enumerate() {
        write!(out,"\x1b[{};{}H",row+1,page.left).unwrap();
        let mut prev = None;
        for x in (0..page.width).step_by(cw) {
            let shade = |start:usize,end:usize| {
                let mut total = 0usize;
                let n = (page.width-x).min(cw);
                let end = end.min(page.height);
                if start >= end { return 255; }
                for iy in start..end {
                    let offset = iy*page.width+x;
                    for &p in &pixels[offset..offset+n] {
                        total += (((p>>16)&255)*3 + ((p>>8)&255)*6 + (p&255)) as usize;
                    }
                }
                232+((total*23)/(10*n*(end-start))) as u8
            };
            let pair = (shade(y,y+ch/2),shade(y+ch/2,y+ch));
            if prev != Some(pair) {
                write!(out,"\x1b[38;5;{};48;5;{}m",pair.0,pair.1).unwrap();
                prev = Some(pair);
            }
            out.extend_from_slice("▀".as_bytes());
        }
        out.extend_from_slice(b"\x1b[0m");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_padding_and_chunk_boundaries() {
        for (size, expected) in ["","Zg==","Zm8=","Zm9v","Zm9vYg==","Zm9vYmE=","Zm9vYmFy"].iter().enumerate() {
            let mut encoded = Vec::new();
            super::base64(&b"foobar"[..size],&mut encoded);
            assert_eq!(encoded,expected.as_bytes());
        }
        let mut encoded = Vec::new();
        super::base64(&[255;3072],&mut encoded);
        assert_eq!(encoded,vec![b'/';4096]);
    }
}
