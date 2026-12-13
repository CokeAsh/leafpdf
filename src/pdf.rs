// Stable C interfaces. Each rendering thread owns its own Poppler document.
use std::{ffi::c_void, fs::File, os::fd::IntoRawFd, path::Path, ptr};
use super::{Frame, Result};

type Handle = *mut c_void;
#[link(name="libpoppler-glib.so.8", kind="dylib", modifiers="+verbatim")]
extern "C" {
    fn poppler_document_new_from_fd(fd: i32, password: Handle, error: Handle) -> Handle;
    fn poppler_document_get_n_pages(doc: Handle) -> i32;
    fn poppler_document_get_page(doc: Handle, index: i32) -> Handle;
    fn poppler_page_get_size(page: Handle, width: *mut f64, height: *mut f64);
    fn poppler_page_render(page: Handle, cr: Handle);
}
#[link(name="libgobject-2.0.so.0", kind="dylib", modifiers="+verbatim")]
extern "C" { fn g_object_unref(obj: Handle); }

#[link(name="libcairo.so.2", kind="dylib", modifiers="+verbatim")]
extern "C" {
    fn cairo_image_surface_create(format:i32, width:i32, height:i32) -> Handle;
    fn cairo_surface_status(surface:Handle) -> i32;
    fn cairo_surface_destroy(surface:Handle);
    fn cairo_surface_flush(surface:Handle);
    fn cairo_image_surface_get_data(surface:Handle) -> *const u32;
    fn cairo_image_surface_get_stride(surface:Handle) -> i32;
    fn cairo_create(surface:Handle) -> Handle;
    fn cairo_set_source_rgb(cr:Handle, r:f64, g:f64, b:f64);
    fn cairo_paint(cr:Handle);
    fn cairo_translate(cr:Handle, x:f64, y:f64);
    fn cairo_scale(cr:Handle, x:f64, y:f64);
    fn cairo_status(cr:Handle) -> i32;
    fn cairo_destroy(cr:Handle);
}

struct Object(Handle);
impl Drop for Object {
    fn drop(&mut self) { unsafe { g_object_unref(self.0) } }
}
pub struct Document(Object);
pub struct Image {
    surface: Handle,
    pub width: usize,
    pub height: usize,
    pub left: usize,
    pub full: (usize,usize),
    pub scroll_step: usize,
    pub pan_step: usize,
}
impl Drop for Image {
    fn drop(&mut self) { unsafe { cairo_surface_destroy(self.surface) } }
}
impl Document {
    pub fn open(path:&Path) -> Result<Self> {
        // Poppler takes ownership of the fd, including on failure.
        let fd = File::open(path)?.into_raw_fd();
        let doc = unsafe { poppler_document_new_from_fd(fd, ptr::null_mut(), ptr::null_mut()) };
        if doc.is_null() { return Err("Cannot open PDF (invalid or password protected)".into()); }
        Ok(Self(Object(doc)))
    }
    pub fn count(&self) -> usize {
        unsafe { poppler_document_get_n_pages(self.0.0).max(0) as usize }
    }
    pub fn draw(&self, f:Frame) -> Result<Image> {
        let page = unsafe { poppler_document_get_page(self.0.0, f.page as i32 - 1) };
        if page.is_null() { return Err("Missing PDF page".into()); }
        let page = Object(page);
        let (mut pw,mut ph) = (0.,0.);
        unsafe { poppler_page_get_size(page.0, &mut pw, &mut ph) };
        if !(pw.is_finite() && ph.is_finite() && pw > 0. && ph > 0.) {
            return Err("Invalid PDF page dimensions".into());
        }
        let w = (usize::from(f.cols)*usize::from(f.cell_w)).clamp(1,8192);
        let h = (usize::from(f.rows-1)*usize::from(f.cell_h)).clamp(1,4320);
        let width_scale = w as f64/pw;
        let fit = if f.fit_width { width_scale } else { width_scale.min(h as f64/ph) };
        let scale = fit * super::ZOOM[f.zoom as usize];
        if !scale.is_finite() || ph*scale > i32::MAX as f64 {
            return Err("Page too tall for this zoom level".into());
        }
        let full_w = (pw*scale).round().max(1.) as usize;
        let full_h = (ph*scale).round().max(1.) as usize;
        let (width,height) = (w.min(full_w),h.min(full_h));
        // Positions in basis points keep the viewport stable across resizes.
        // Cap each step at half a screen to avoid gaps at high magnification.
        let axis = |full:usize, visible:usize, position:usize| {
            let overflow = full-visible;
            if overflow == 0 { return (0,0); }
            let step = (visible*5000/overflow).clamp(1,1500);
            let offset = (overflow as u64 * position as u64 / 10000) as usize;
            (offset,step)
        };
        let (x,pan_step) = axis(full_w,width,f.x);
        let (y,scroll_step) = axis(full_h,height,f.y);
        let left = (w-width)/(2*usize::from(f.cell_w))+1;
        unsafe {
            // CAIRO_FORMAT_RGB24 stores one native-endian 0xXXRRGGBB word per pixel.
            let surface = cairo_image_surface_create(1,width as i32,height as i32);
            let image = Image {surface,width,height,left,scroll_step,pan_step,full:(full_w,full_h)};
            if cairo_surface_status(surface) != 0 { return Err("Cannot allocate page".into()); }
            let cr = cairo_create(surface);
            cairo_set_source_rgb(cr,1.,1.,1.);
            cairo_paint(cr);
            cairo_translate(cr,-(x as f64),-(y as f64));
            cairo_scale(cr,scale,scale);
            poppler_page_render(page.0,cr);
            let status = cairo_status(cr);
            cairo_destroy(cr);
            cairo_surface_flush(surface);
            if status != 0 || cairo_surface_status(surface) != 0 {
                return Err("PDF rendering failed".into());
            }
            Ok(image)
        }
    }
}
impl Image {
    pub fn pixels(&self) -> &[u32] {
        // The flushed RGB24 surface stays alive and immutable for this borrow.
        unsafe {
            assert_eq!(cairo_image_surface_get_stride(self.surface) as usize, self.width*4);
            let data = cairo_image_surface_get_data(self.surface);
            assert!(!data.is_null());
            std::slice::from_raw_parts(data, self.width*self.height)
        }
    }
}

// Only read local GoTo destinations. Never execute a document's actions.
#[repr(C)]
struct Action {
    kind: i32,
    title: *const std::ffi::c_char,
    dest: *mut Destination,
}
#[repr(C)]
struct Destination {
    kind: i32,
    page: i32,
    coords: [f64;5],
    name: *const std::ffi::c_char,
    flags: u32,
}
extern "C" {
    fn poppler_index_iter_new(doc:Handle) -> Handle;
    fn poppler_index_iter_get_child(iter:Handle) -> Handle;
    fn poppler_index_iter_get_action(iter:Handle) -> *mut Action;
    fn poppler_index_iter_next(iter:Handle) -> i32;
    fn poppler_index_iter_free(iter:Handle);
    fn poppler_action_free(action:*mut Action);
    fn poppler_document_find_dest(doc:Handle,name:*const std::ffi::c_char) -> *mut Destination;
    fn poppler_dest_free(dest:*mut Destination);
}

pub struct Bookmark {
    pub title: String,
    pub depth: usize,
    pub page: Option<usize>,
}

impl Document {
    pub fn outline(&self) -> Vec<Bookmark> {
        let mut entries = Vec::new();
        unsafe { self.walk_index(poppler_index_iter_new(self.0.0),0,&mut entries); }
        entries
    }

    // Poppler owns the strings until the action is freed. Each child iterator
    // and resolved named destination is separately owned by the caller.
    unsafe fn walk_index(&self, iter:Handle, depth:usize, entries:&mut Vec<Bookmark>) {
        if iter.is_null() { return; }
        while entries.len() < 50_000 {
            let action = poppler_index_iter_get_action(iter);
            if !action.is_null() {
                let mut title = String::new();
                if !(*action).title.is_null() {
                    title = std::ffi::CStr::from_ptr((*action).title).to_string_lossy()
                        .chars().filter(|c| !c.is_control()).take(512).collect();
                }
                let mut page = None;
                if (*action).kind == 2 && !(*action).dest.is_null() {
                    let mut dest = (*action).dest;
                    let named = (*dest).kind == 9 && !(*dest).name.is_null();
                    if named { dest = poppler_document_find_dest(self.0.0,(*dest).name); }
                    if !dest.is_null() {
                        let n = (*dest).page as usize;
                        if (1..=self.count()).contains(&n) { page = Some(n); }
                        if named { poppler_dest_free(dest); }
                    }
                }
                poppler_action_free(action);
                entries.push(Bookmark { title, depth, page });
            }
            if depth < 64 {
                self.walk_index(poppler_index_iter_get_child(iter),depth+1,entries);
            }
            if poppler_index_iter_next(iter) == 0 { break; }
        }
        poppler_index_iter_free(iter);
    }
}
