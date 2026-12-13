// Apple PDFKit and Core Graphics bridge (src/apple.m).
use std::{ffi::{c_char,c_void,CStr,CString},os::unix::ffi::OsStrExt,path::Path};
use crate::{Frame,Result};

type Handle = *mut c_void;
type Emit = unsafe extern "C" fn(Handle,*const c_char,usize,usize);
extern "C" {
    fn leaf_open(path:*const c_char) -> Handle;
    fn leaf_close(doc:Handle);
    fn leaf_count(doc:Handle) -> usize;
    fn leaf_dimensions(doc:Handle,index:usize,w:*mut f64,h:*mut f64) -> i32;
    fn leaf_draw(doc:Handle,index:usize,pixels:*mut u32,w:usize,h:usize,
                 full_w:usize,full_h:usize,x:usize,y:usize) -> i32;
    fn leaf_text(doc:Handle,emit:Emit,state:Handle);
    fn leaf_outline(doc:Handle,emit:Emit,state:Handle);
}

pub struct Document(Handle);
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
impl Drop for Document {
    fn drop(&mut self) { unsafe { leaf_close(self.0); } }
}
impl Document {
    pub fn open(path:&Path) -> Result<Self> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        let doc = unsafe { leaf_open(name.as_ptr()) };
        if doc.is_null() { return Err("Cannot open PDF (invalid or password protected)".into()); }
        Ok(Self(doc))
    }
    pub fn count(&self) -> usize { unsafe { leaf_count(self.0) } }

    pub fn draw(&self,f:Frame) -> Result<Image> {
        let (mut w,mut h) = (0.,0.);
        if unsafe { leaf_dimensions(self.0,f.page-1,&mut w,&mut h) } == 0 {
            return Err("Missing PDF page".into());
        }
        let crate::layout::Layout {width,height,left,full_w,full_h,x,y,scroll_step,pan_step} = f.layout(w,h)?;
        // The bitmap context is released synchronously before this buffer moves.
        let mut pixels = vec![0u32;width*height];
        if unsafe { leaf_draw(self.0,f.page-1,pixels.as_mut_ptr(),width,height,full_w,full_h,x,y) } == 0 {
            return Err("Core Graphics rendering failed".into());
        }
        Ok(Image {pixels,width,height,left,full:(full_w,full_h),scroll_step,pan_step})
    }

    pub fn text(&self) -> String {
        unsafe extern "C" fn append(state:Handle,text:*const c_char,_:usize,page:usize) {
            let out = &mut *state.cast::<String>();
            if page>1 { out.push('\x0c'); }
            if !text.is_null() { out.push_str(&CStr::from_ptr(text).to_string_lossy().replace('\x0c'," ")); }
        }
        let mut out = String::new();
        unsafe { leaf_text(self.0,append,std::ptr::from_mut(&mut out).cast()); }
        out
    }

    pub fn outline(&self) -> Vec<Bookmark> {
        unsafe extern "C" fn append(state:Handle,text:*const c_char,depth:usize,page:usize) {
            let title = if text.is_null() { String::new() } else {
                CStr::from_ptr(text).to_string_lossy().chars().filter(|c| !c.is_control()).take(512).collect()
            };
            (*state.cast::<Vec<Bookmark>>()).push(Bookmark {title,depth,page:(page!=0).then_some(page)});
        }
        let mut out = Vec::new();
        unsafe { leaf_outline(self.0,append,std::ptr::from_mut(&mut out).cast()); }
        out
    }
}
