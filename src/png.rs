// PNG for direct terminal transport. A fixed no-filter scanline layout and
// fast DEFLATE keep encoding cost low for pages with large flat regions.
use super::{pdf::Image, Result};
#[cfg(not(target_os="macos"))]
use std::ffi::c_void;

#[cfg(not(target_os="macos"))]
#[cfg_attr(windows,link(name="libdeflate",kind="raw-dylib"))]
#[cfg_attr(unix,link(name="deflate",kind="static"))]
extern "C" {
    fn libdeflate_alloc_compressor(level:i32) -> *mut c_void;
    fn libdeflate_free_compressor(c:*mut c_void);
    fn libdeflate_zlib_compress_bound(c:*mut c_void, size:usize) -> usize;
    fn libdeflate_zlib_compress(c:*mut c_void, input:*const u8, size:usize,
                                output:*mut u8, capacity:usize) -> usize;
    fn libdeflate_crc32(crc:u32, bytes:*const u8, len:usize) -> u32;
}

#[cfg(target_os="macos")]
#[link(name="z")]
extern "C" {
    fn compressBound(len:usize) -> usize;
    fn compress2(out:*mut u8,len:*mut usize,data:*const u8,input:usize,level:i32) -> i32;
    fn crc32(crc:usize,ptr:*const u8,len:u32) -> usize;
}

fn chunk(png:&mut Vec<u8>, name:&[u8;4], data:&[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(name);
    png.extend_from_slice(data);
    let block = &png[start..];
    #[cfg(target_os="macos")]
    let crc = unsafe { crc32(0,block.as_ptr(),block.len() as u32) as u32 };
    #[cfg(not(target_os="macos"))]
    let crc = unsafe { libdeflate_crc32(0,block.as_ptr(),block.len()) };
    png.extend_from_slice(&crc.to_be_bytes());
}

impl Image {
    pub fn png(&self, compact:bool) -> Result<Vec<u8>> {
        // The indexed path keeps the original raster size. Use one byte
        // per pixel and the same color mapping as compact Sixel output.
        let stride = self.width * if compact { 1 } else { 3 } + 1;
        let mut raw = vec![0u8;stride*self.height];
        for (row, pixels) in raw.chunks_exact_mut(stride).zip(self.pixels().chunks_exact(self.width)) {
            if compact {
                for (dst, &p) in row[1..].iter_mut().zip(pixels) {
                    *dst = super::sixel::index(p,true) as u8;
                }
                continue;
            }
            for (rgb, &p) in row[1..].chunks_exact_mut(3).zip(pixels) {
                rgb.copy_from_slice(&p.to_be_bytes()[1..]);
            }
        }
        // Each render thread owns its compressor. Input and output buffers
        // are disjoint and live through the call. Only encoded bytes are read.
        #[cfg(target_os="macos")]
        let compressed = unsafe {
            let mut len = compressBound(raw.len());
            let mut buf = Vec::with_capacity(len);
            if compress2(buf.as_mut_ptr(),&mut len,raw.as_ptr(),raw.len(),if compact { 5 } else { 1 }) != 0 {
                return Err("PNG compression failed".into());
            }
            buf.set_len(len);
            buf
        };
        #[cfg(not(target_os="macos"))]
        let compressed = unsafe {
            let c = libdeflate_alloc_compressor(if compact { 5 } else { 1 });
            if c.is_null() { return Err("Cannot allocate PNG compressor".into()); }
            let capacity = libdeflate_zlib_compress_bound(c,raw.len());
            let mut buf = Vec::with_capacity(capacity);
            let len = libdeflate_zlib_compress(c,raw.as_ptr(),raw.len(),buf.as_mut_ptr(),capacity);
            libdeflate_free_compressor(c);
            if len == 0 || len > capacity { return Err("PNG compression failed".into()); }
            buf.set_len(len);
            buf
        };
        let mut png = Vec::with_capacity(compressed.len()+57);
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut header = [0;13];
        header[..4].copy_from_slice(&(self.width as u32).to_be_bytes());
        header[4..8].copy_from_slice(&(self.height as u32).to_be_bytes());
        header[8] = 8;
        header[9] = if compact { 3 } else { 2 };
        chunk(&mut png,b"IHDR",&header);
        if compact {
            let mut palette = Vec::with_capacity(232*3);
            for c in 0..216u8 {
                palette.extend_from_slice(&[c/36*51,c/6%6*51,c%6*51]);
            }
            for gray in 0..16u8 { palette.extend_from_slice(&[gray*17;3]); }
            chunk(&mut png,b"PLTE",&palette);
        }
        chunk(&mut png,b"IDAT",&compressed);
        chunk(&mut png,b"IEND",&[]);
        Ok(png)
    }
}
