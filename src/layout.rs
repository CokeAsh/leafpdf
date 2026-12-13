use crate::{Frame,Result};

pub struct Layout {
    pub width:usize, pub height:usize, pub left:usize,
    pub full_w:usize, pub full_h:usize, pub x:usize, pub y:usize,
    pub pan_step:usize, pub scroll_step:usize,
    #[cfg(not(target_os="macos"))]
    pub scale:f64,
}

impl Frame {
    pub fn layout(self,pw:f64,ph:f64) -> Result<Layout> {
        let f = self;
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
        Ok(Layout {width,height,left,full_w,full_h,x,y,pan_step,scroll_step,
            #[cfg(not(target_os="macos"))] scale })
    }
}
