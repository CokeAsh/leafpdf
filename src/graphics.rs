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
        Ok("sixels")
    }
}

fn base64(data:&[u8], out:&mut Vec<u8>) {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in data.chunks(3) {
        let a = chunk[0] as usize;
        let b = chunk.get(1).copied().unwrap_or(0) as usize;
        let c = chunk.get(2).copied().unwrap_or(0) as usize;
        out.extend_from_slice(&[
            alphabet[a>>2], alphabet[(a&3)*16+(b>>4)],
            if chunk.len()>1 { alphabet[(b&15)*4+(c>>6)] } else { b'=' },
            if chunk.len()>2 { alphabet[c&63] } else { b'=' },
        ]);
    }
}

pub fn inline(page:&Image, f:Frame, format:&str) -> Result<Vec<u8>> {
    let png = page.png(f.compact)?;
    let mut out = Vec::with_capacity(png.len()*4/3+256);
    let cols = page.width.div_ceil(f.cell_w as usize);
    let rows = page.height.div_ceil(f.cell_h as usize);
    write!(out,"\x1b[1;{}H",page.left)?;
    if format == "kitty" {
        // Replace our previous image by ID. Quiet mode prevents replies
        // from being interpreted as keystrokes. C=1 keeps the cursor still.
        let id = std::process::id();
        let mut chunks = png.chunks(3072).peekable();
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
        if png.len() <= 750_000 {
            write!(out,"\x1b]1337;File={args}:")?;
            base64(&png,&mut out);
            out.push(7);
        } else {
            write!(out,"\x1b]1337;MultipartFile={args}\x07")?;
            for chunk in png.chunks(750_000) {
                out.extend_from_slice(b"\x1b]1337;FilePart=");
                base64(chunk,&mut out);
                out.push(7);
            }
            out.extend_from_slice(b"\x1b]1337;FileEnd\x07");
        }
    }
    Ok(out)
}
