// PDFium references the input buffer until FPDF_CloseDocument. Serialize
// library calls across the interactive and prefetch threads.
use std::{ffi::c_void, path::Path, ptr::null_mut, sync::{Mutex,Once}};
use crate::{Frame,Result};
type Handle = *mut c_void;
static LOCK: Mutex<()> = Mutex::new(());
static INIT: Once = Once::new();

#[link(name="pdfium",kind="raw-dylib")]
extern "system" {
    fn FPDF_InitLibrary();
    fn FPDF_LoadMemDocument64(data:*const u8,size:usize,password:*const u8) -> Handle;
    fn FPDF_CloseDocument(doc:Handle);
    fn FPDF_GetPageCount(doc:Handle) -> i32;
    fn FPDF_LoadPage(doc:Handle,index:i32) -> Handle;
    fn FPDF_ClosePage(page:Handle);
    fn FPDF_GetPageWidthF(page:Handle) -> f32;
    fn FPDF_GetPageHeightF(page:Handle) -> f32;
    fn FPDFBitmap_CreateEx(w:i32,h:i32,format:i32,data:*mut u32,stride:i32) -> Handle;
    fn FPDFBitmap_Destroy(bitmap:Handle);
    fn FPDF_RenderPageBitmap(bitmap:Handle,page:Handle,x:i32,y:i32,w:i32,h:i32,rotation:i32,flags:i32);
    fn FPDFText_LoadPage(page:Handle) -> Handle;
    fn FPDFText_CountChars(text:Handle) -> i32;
    fn FPDFText_GetText(text:Handle,start:i32,count:i32,buf:*mut u16) -> i32;
    fn FPDFText_ClosePage(text:Handle);
    fn FPDFBookmark_GetFirstChild(doc:Handle,parent:Handle) -> Handle;
    fn FPDFBookmark_GetNextSibling(doc:Handle,item:Handle) -> Handle;
    fn FPDFBookmark_GetTitle(item:Handle,out:*mut u16,len:u32) -> u32;
    fn FPDFBookmark_GetDest(doc:Handle,item:Handle) -> Handle;
    fn FPDFBookmark_GetAction(item:Handle) -> Handle;
    fn FPDFAction_GetType(action:Handle) -> u32;
    fn FPDFAction_GetDest(doc:Handle,action:Handle) -> Handle;
    fn FPDFDest_GetDestPageIndex(doc:Handle,dest:Handle) -> i32;
}
pub struct Document { doc:Handle, _bytes:Vec<u8>, count:usize }
struct Page(Handle);
impl Drop for Page {
    fn drop(&mut self) { unsafe { FPDF_ClosePage(self.0) } }
}
impl Drop for Document {
    fn drop(&mut self) {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { FPDF_CloseDocument(self.doc) }
    }
}
pub struct Bookmark {
    pub title:String,
    pub depth:usize,
    pub page:Option<usize>,
}
pub struct Image {
    pixels:Vec<u32>,
    pub width:usize,
    pub height:usize,
    pub left:usize,
    pub full:(usize,usize),
    pub scroll_step:usize,
    pub pan_step:usize,
}

impl Image {
    pub fn pixels(&self) -> &[u32] { &self.pixels }
}
impl Document {
    pub fn open(path:&Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        let _guard = LOCK.lock().unwrap();
        unsafe {
            INIT.call_once(|| FPDF_InitLibrary());
            let doc = FPDF_LoadMemDocument64(bytes.as_ptr(),bytes.len(),std::ptr::null());
            if doc.is_null() { return Err("Cannot open PDF (invalid or password protected)".into()); }
            Ok(Self {doc,_bytes:bytes,count:FPDF_GetPageCount(doc).max(0) as usize})
        }
    }
    pub fn count(&self) -> usize { self.count }
    // Caller holds LOCK until the page is dropped.
    unsafe fn load(&self,index:usize) -> Result<Page> {
        let page = FPDF_LoadPage(self.doc,index as i32);
        if page.is_null() { return Err("Missing PDF page".into()); }
        Ok(Page(page))
    }
    pub fn draw(&self,f:Frame) -> Result<Image> {
        let _guard = LOCK.lock().unwrap();
        unsafe {
            let page = self.load(f.page-1)?;
            let crate::layout::Layout {width,height,left,full_w,full_h,x,y,scroll_step,pan_step} =
                f.layout(FPDF_GetPageWidthF(page.0) as f64,FPDF_GetPageHeightF(page.0) as f64)?;
            let mut pixels = vec![u32::MAX;width*height];
            // BGRA in little-endian memory matches the shared 0xAARRGGBB encoder.
            let bmp = FPDFBitmap_CreateEx(width as i32,height as i32,4,pixels.as_mut_ptr(),(4*width) as i32);
            if bmp.is_null() { return Err("PDFium bitmap allocation failed".into()); }
            FPDF_RenderPageBitmap(bmp,page.0,-(x as i32),-(y as i32),full_w as i32,full_h as i32,0,1);
            FPDFBitmap_Destroy(bmp);
            Ok(Image {pixels,width,height,left,full:(full_w,full_h),scroll_step,pan_step})
        }
    }
    pub fn text(&self) -> String {
        let mut out = String::new();
        for i in 0..self.count {
            if i>0 { out.push('\x0c'); }
            let _guard = LOCK.lock().unwrap();
            unsafe {
                let Ok(page) = self.load(i) else { continue };
                let text = FPDFText_LoadPage(page.0);
                if text.is_null() { continue; }
                let count = FPDFText_CountChars(text);
                if count>0 {
                    let mut buf = vec![0u16;count as usize+1];
                    let n = FPDFText_GetText(text,0,count,buf.as_mut_ptr());
                    if n>0 { out.push_str(&String::from_utf16_lossy(&buf[..n as usize-1]).replace('\x0c'," ")); }
                }
                FPDFText_ClosePage(text);
            }
        }
        out
    }
    pub fn outline(&self) -> Vec<Bookmark> {
        let _guard = LOCK.lock().unwrap();
        let mut out = Vec::new();
        unsafe { self.visit(null_mut(),0,&mut out); }
        out
    }
    unsafe fn visit(&self,parent:Handle,depth:usize,out:&mut Vec<Bookmark>) {
        if depth>64 { return; }
        let mut item = FPDFBookmark_GetFirstChild(self.doc,parent);
        while !item.is_null() && out.len()<50000 {
            let len = FPDFBookmark_GetTitle(item,null_mut(),0);
            let mut title = String::new();
            if (2..=65536).contains(&len) {
                let mut buf = vec![0;(len as usize).div_ceil(2)];
                FPDFBookmark_GetTitle(item,buf.as_mut_ptr(),len);
                title = String::from_utf16_lossy(&buf).chars().filter(|c| !c.is_control()).take(512).collect();
            }
            let mut dest = FPDFBookmark_GetDest(self.doc,item);
            if dest.is_null() {
                let action = FPDFBookmark_GetAction(item);
                if !action.is_null() && FPDFAction_GetType(action)==1 {
                    dest = FPDFAction_GetDest(self.doc,action);
                }
            }
            let i = if dest.is_null() { -1 } else { FPDFDest_GetDestPageIndex(self.doc,dest) };
            let page = usize::try_from(i).ok().filter(|&n| n<self.count).map(|n| n+1);
            out.push(Bookmark {title,depth,page});
            self.visit(item,depth+1,out);
            item = FPDFBookmark_GetNextSibling(self.doc,item);
        }
    }
}
