//! Full PDF previews share the two PDF workers with thumbnails. Windows.Data.Pdf can release
//! Direct3D resources during DLL detach, when DXGI can no longer tear them down in the UI process.

use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use super::{Kind, PDF_MISSING, PDF_MISSING_WHY, exchange, note_pdf_missing, pdf_host};
use crate::shell::{OsError, PdfRender, ShellError};
use arke_core::thumbs::Thumbnail;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Page {
    pages: u32,
    width: u32,
    height: u32,
    #[serde(skip)]
    pub(super) rgba: Vec<u8>,
}

impl Page {
    pub(super) fn render(path: &Path, page: u32, max: (u32, u32)) -> Result<Self, String> {
        let PdfRender { pages, image } = render(path, page, max)?;
        Ok(Self {
            pages,
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }

    pub(super) fn read_pixels(&mut self, input: &mut impl Read) -> io::Result<()> {
        // Match the renderer's per-side limit before allocating from a host-supplied length.
        if self.pages == 0
            || !(1..=crate::platform::sys::PDF_MAX_SIDE).contains(&self.width)
            || !(1..=crate::platform::sys::PDF_MAX_SIDE).contains(&self.height)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid PDF page header",
            ));
        }
        self.rgba.resize((self.width * self.height * 4) as usize, 0);
        input.read_exact(&mut self.rgba)
    }
}

#[cfg(not(test))]
pub(super) fn render(path: &Path, page: u32, max: (u32, u32)) -> Result<PdfRender, String> {
    crate::platform::sys::render_pdf_page(path, page, max).map_err(|e| match &e {
        crate::shell::PlatformError::Os(os) if os.is_class_not_registered() => {
            PDF_MISSING_WHY.to_owned()
        }
        _ => format!("the PDF renderer failed: {e}"),
    })
}

#[cfg(test)]
fn render(path: &Path, page: u32, max: (u32, u32)) -> Result<PdfRender, String> {
    super::make(Kind::Pdf, path, max.0)?;
    let (width, height) = (max.0.clamp(1, 32), max.1.clamp(1, 32));
    Ok(PdfRender {
        pages: 3,
        image: Thumbnail {
            width,
            height,
            rgba: [page as u8, b'\n', b'\r', 255].repeat((width * height) as usize),
        },
    })
}

fn missing_component() -> ShellError {
    const CLASS_NOT_REGISTERED: i32 = -2_147_221_164;
    OsError::new(CLASS_NOT_REGISTERED, PDF_MISSING_WHY).into()
}

pub(crate) fn pdf_page(path: &Path, page: u32, max: (u32, u32)) -> Result<PdfRender, ShellError> {
    if PDF_MISSING.load(Ordering::Relaxed) {
        return Err(missing_component());
    }
    let reply = exchange(&mut pdf_host(), Kind::PdfPage { page, max }, path, 0)
        .map_err(|e| ShellError::Host(e.to_string()))?
        .ok_or_else(|| ShellError::Host("PDF host stalled or exited".into()))?;
    if reply.pdf_missing {
        note_pdf_missing();
        return Err(missing_component());
    }
    let Page {
        pages,
        width,
        height,
        rgba,
    } = reply.page.ok_or_else(|| {
        ShellError::Host(
            reply
                .why
                .unwrap_or_else(|| "PDF host returned no page".into()),
        )
    })?;
    Ok(PdfRender {
        pages,
        image: Thumbnail {
            width,
            height,
            rgba,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_or_incomplete_pixels_are_rejected() {
        let mut page = Page {
            pages: 1,
            width: u32::MAX,
            height: 2,
            rgba: Vec::new(),
        };
        assert_eq!(
            page.read_pixels(&mut io::empty()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(page.rgba.is_empty());
        page.width = 2;
        assert_eq!(
            page.read_pixels(&mut &[0; 15][..]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
