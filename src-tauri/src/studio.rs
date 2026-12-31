//! The picture being worked on, with the slow parts kept ready so the preview feels instant.

use crate::art::{self, Art, Cut};
use crate::foil::{Foil, Painter};
use crate::look::{self, Kind, Look, Shape, FULL};
use image::RgbaImage;
use serde::Serialize;

#[derive(Default)]
pub struct Studio {
    art: Option<Art>,
    shape: Option<Shape>,
    small: Option<(usize, Shape)>,
    foil: Option<(Foil, Painter)>,
}

#[derive(Serialize)]
pub struct Opened {
    cut: Cut,
    /// The artwork fills its own outline, so foil needs a wider edge to be seen.
    solid: bool,
}

impl Studio {
    pub fn open(&mut self, bytes: &[u8]) -> Result<Opened, String> {
        let art = art::open(bytes)?;
        let ink: f32 = art.px.iter().map(|p| p[3]).sum();
        let opened = Opened { cut: art.cut, solid: ink / art.px.len() as f32 > 0.6 };
        *self = Studio { art: Some(art), ..Default::default() };
        Ok(opened)
    }

    pub fn shape(&self) -> Option<&Shape> {
        self.shape.as_ref()
    }

    pub fn paint(&mut self, look: &Look, n: usize, t: f32) -> Result<RgbaImage, String> {
        let art = self.art.as_ref().ok_or("Choose a picture first.")?;
        let n = n.clamp(16, FULL);
        if look.kind == Kind::Original {
            return Ok(look::original(&art.whole, n));
        }
        if !self.shape.as_ref().is_some_and(|s| s.fits(look)) {
            self.shape = Some(Shape::new(art, look));
            self.small = None;
        }
        let full = self.shape.as_ref().expect("made above");
        if n != FULL && self.small.as_ref().map(|s| s.0) != Some(n) {
            self.small = Some((n, full.resized(n)));
        }
        if look.kind == Kind::Foil && self.foil.as_ref().map(|f| &f.0) != Some(&look.foil) {
            self.foil = Some((look.foil.clone(), look.foil.painter()));
        }
        let shape = if n == FULL { full } else { &self.small.as_ref().expect("made above").1 };
        Ok(shape.paint(look, self.foil.as_ref().map(|f| &f.1), t))
    }
}

/// A look by its plain name, with the usual settings.
pub fn named(name: &str) -> Result<Look, String> {
    let kind = match name {
        "sticker" => Kind::Sticker,
        "foil" => Kind::Foil,
        "original" => Kind::Original,
        _ => return Err(format!("There is no look called {name}. Use sticker, foil or original.")),
    };
    let colors = ["#ff5fa0", "#ffb84d", "#f4f36a", "#5df2a0", "#4fc3ff", "#a878ff"].map(String::from).to_vec();
    let foil = Foil { colors, seed: 7, shift: 10.0, wave: 52.0, swirl: 46.0, angle: 58.0, shine: 60.0, glitter: 45.0, edge: 26.0 };
    Ok(Look { kind, padding: 18.0, border: None, foil })
}
