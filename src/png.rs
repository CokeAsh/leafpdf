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
    finish_chunk(png,start);
}

fn finish_chunk(png:&mut Vec<u8>, start:usize) {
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
        // Blank margins and solid fills often repeat across hundreds of rows.
        // Reuse their converted bytes without changing the PNG filter or colors.
        let mut previous = None;
        for (row, pixels) in raw.chunks_exact_mut(stride).zip(self.pixels().chunks_exact(self.width)) {
            if let Some((source, encoded)) = previous {
                if pixels == source {
                    row.copy_from_slice(encoded);
                    continue;
                }
            }
            if compact {
                for (dst, &p) in row[1..].iter_mut().zip(pixels) {
                    *dst = super::sixel::index(p,true) as u8;
                }
            } else {
                for (rgb, &p) in row[1..].chunks_exact_mut(3).zip(pixels) {
                    rgb.copy_from_slice(&p.to_be_bytes()[1..]);
                }
            }
            previous = Some((pixels, &row[..]));
        }
        let mut png = Vec::with_capacity(if compact { 768 } else { 64 });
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
        // Write IDAT in place. Keep room for its CRC and the 12-byte IEND.
        let offset = png.len();
        png.extend_from_slice(b"\0\0\0\0IDAT");
        let level = if compact { 5 } else { 1 };
        #[cfg(target_os="macos")]
        let capacity = unsafe { compressBound(raw.len()) };
        #[cfg(not(target_os="macos"))]
        let (compressor,capacity) = unsafe {
            let c = libdeflate_alloc_compressor(level);
            if c.is_null() { return Err("Cannot allocate PNG compressor".into()); }
            (c,libdeflate_zlib_compress_bound(c,raw.len()))
        };
        png.reserve(capacity+16);
        let output = png.spare_capacity_mut().as_mut_ptr().cast::<u8>();
        // Both backends initialize at most capacity bytes in the spare slice.
        #[cfg(target_os="macos")]
        let len = unsafe {
            let mut len = capacity;
            if compress2(output,&mut len,raw.as_ptr(),raw.len(),level) != 0 {
                return Err("PNG compression failed".into());
            }
            len
        };
        #[cfg(not(target_os="macos"))]
        let len = unsafe {
            let len = libdeflate_zlib_compress(compressor,raw.as_ptr(),raw.len(),output,capacity);
            libdeflate_free_compressor(compressor);
            len
        };
        if len == 0 || len > capacity { return Err("PNG compression failed".into()); }
        unsafe { png.set_len(png.len()+len); }
        png[offset..offset+4].copy_from_slice(&(len as u32).to_be_bytes());
        finish_chunk(&mut png,offset+4);
        chunk(&mut png,b"IEND",&[]);
        Ok(png)
    }
}
