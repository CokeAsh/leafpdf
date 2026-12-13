use std::io::Write;

// 216 RGB cube colors plus neutral shades for antialiased text.
pub fn index(rgb:u32, compact:bool) -> usize {
    let (r,g,b) = ((rgb>>16)&255, (rgb>>8)&255, rgb&255);
    if r == g && g == b {
        // Four evenly spaced grays in SSH mode keep strokes antialiased
        // while removing most sparse planes around letter edges.
        let shade = if compact { (r*3+127)/255*5 } else { (r*15+127)/255 };
        return 216 + shade as usize;
    }
    let level = |v| (v+25u32)/51;
    (level(r)*36+level(g)*6+level(b)) as usize
}

fn run(out:&mut Vec<u8>, n:usize, bits:u8) {
    if n <= 3 { out.resize(out.len()+n, 63+bits); }
    else { write!(out,"!{n}").unwrap(); out.push(63+bits); }
}

#[derive(Default)]
struct Plane {
    bytes: Vec<u8>,
    end: usize,
    start: usize,
    mask: u8,
}
impl Plane {
    // Add one column to this color plane, skipping empty spans in constant time.
    fn add(&mut self, x:usize, mask:u8) {
        if x != self.end || mask != self.mask {
            run(&mut self.bytes,self.end-self.start,self.mask);
            run(&mut self.bytes,x-self.end,0);
            self.start = x;
            self.mask = mask;
        }
        self.end = x+1;
    }
}

pub fn encode(pixels:&[u32], width:usize, height:usize, left:usize, row:usize, compact:bool) -> Vec<u8> {
    let mut out = format!("\x1b[{row};{left}H\x1bP0;1;0q\"1;1;{width};{height}").into_bytes();
    // P2=1 keeps the old image visible during decoding. Every band
    // explicitly paints its white base, so no old pixels survive.
    out.extend_from_slice(b"#231;2;100;100;100");
    let workers = if pixels.len() >= 750_000 {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
    } else { 1 };
    if workers == 1 {
        encode_bands(pixels,width,&mut out,compact);
    } else {
        // Each strip starts on a six-row boundary. Join in display order
        // inside a single DCS so the terminal sees one image per frame.
        let chunk = height.div_ceil(6*workers)*6*width;
        std::thread::scope(|scope| {
            let mut strips = pixels.chunks(chunk);
            let first = strips.next().unwrap();
            let jobs: Vec<_> = strips.map(|strip| scope.spawn(move || {
                let mut bytes = Vec::new();
                encode_bands(strip,width,&mut bytes,compact);
                bytes
            })).collect();
            encode_bands(first,width,&mut out,compact);
            for job in jobs {
                out.push(b'-');
                out.extend_from_slice(&job.join().unwrap());
            }
        });
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

fn encode_bands(pixels:&[u32],width:usize,out:&mut Vec<u8>,compact:bool) {
    let mut planes:Vec<Plane> = (0..232).map(|_| Plane::default()).collect();
    let mut defined = [false;232];
    let mut masks = [0u8;232];
    let mut colors = [0usize;6];
    for (band,rows) in pixels.chunks(6*width).enumerate() {
        if band != 0 { out.push(b'-'); }
        out.extend_from_slice(b"#231");
        let lines = rows.len()/width;
        run(out,width,(1<<lines)-1);
        // Fast path for blank lines and margins. Ignore the unused RGB24 byte.
        if rows.chunks(64).all(|block| block.iter().fold(!0u32, |a,b| a & b) & 0xffffff == 0xffffff) {
            continue;
        }
        for x in 0..width {
            let mut count = 0;
            for y in 0..lines {
                let rgb = rows[y*width+x]&0xffffff;
                if rgb == 0xffffff { continue; }
                let c = index(rgb,compact);
                if c == 231 { continue; }
                if masks[c] == 0 { colors[count] = c; count += 1; }
                masks[c] |= 1<<y;
            }
            for &c in &colors[..count] {
                planes[c].add(x,masks[c]);
                masks[c] = 0;
            }
        }
        for (c,p) in planes.iter_mut().enumerate() {
            if p.end == 0 { continue; }
            write!(out,"$#{c}").unwrap();
            if !defined[c] {
                let (r,g,b) = if c < 216 { (c/36*20,c/6%6*20,c%6*20) }
                    else { let v = ((c-216)*100+7)/15; (v,v,v) };
                write!(out,";2;{r};{g};{b}").unwrap();
                defined[c] = true;
            }
            out.extend_from_slice(&p.bytes);
            run(out,p.end-p.start,p.mask);
            p.bytes.clear();
            p.start = 0;
            p.end = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_overlapping_planes_and_partial_last_band() {
        let mut pixels = [0xffffff; 8*7];
        pixels[0] = 0xff0000;
        pixels[8] = 0x0000ff;
        pixels[5*8] = 0xff0000;
        pixels[6*8+7] = 0;
        let bytes = encode(&pixels,8,7,3,1,false);
        // Blue row 1 is bit 1, red rows 0 and 5 are bits 0 and 5.
        assert_eq!(bytes, concat!(
            "\x1b[1;3H\x1bP0;1;0q\"1;1;8;7#231;2;100;100;100",
            "#231!8~$#5;2;0;0;100A$#180;2;100;0;0`",
            "-#231!8@$#216;2;0;0;0!7?@\x1b\\"
        ).as_bytes());
    }

    #[test]
    fn separates_runs_across_empty_columns() {
        let mut plane = Plane::default();
        for x in [0,1,2,3,8,9,10] { plane.add(x,1); }
        plane.add(11,2);
        assert_eq!(plane.bytes,b"!4@!4?@@@");
    }
}
