//! In dual EMF, an EMF+ fill can be missing from the fallback records.
//! Only supply evidence of a ground. The words and their ink still come
//! from EMF and are subject to the usual clips and later covering paint.
use super::*;
use sight::{Span, holds, meet};

const MAX_PAINTS: usize = 4096;

struct Layer {
    area: Span,
    clip: Sight,
    ink: Option<[u8; 3]>,
    oval: bool,
    label: Option<String>,
}

#[derive(Default)]
pub(super) struct Grounds {
    brushes: HashMap<u16, u32>,
    fonts: HashSet<u16>,
    layers: Vec<Layer>,
    letters: usize,
    /// GetDC makes the next ordinary EMF records part of EMF+.
    dc: bool,
}

impl Grounds {
    fn colour(&self, flags: u16, r: Record<'_>) -> Result<Option<[u8; 3]>> {
        let value = r.dword(0)?;
        let paint = if flags & 0x8000 != 0 {
            Some(value)
        } else {
            u16::try_from(value)
                .ok()
                .and_then(|id| self.brushes.get(&id).copied())
        };
        Ok(paint.filter(|v| v >> 24 == 255).map(|v| level(argb(v))))
    }

    pub(super) fn step(
        &mut self,
        k: u16,
        flags: u16,
        r: Record<'_>,
        t: Transform,
        clip: &Sight,
        figures: &HashMap<u16, Figure>,
    ) -> Result<()> {
        self.dc = k == 0x4004;
        let id = flags & 255;
        let small = flags & 0x4000 != 0;
        let place = |figure: Figure| {
            let Figure::Lines(mut points) = figure else {
                return Err(short());
            };
            t.map_points(&mut points);
            rectangle(&points).ok_or_else(short)
        };
        let ink = if matches!(k, 0x400a | 0x400e | 0x4014 | 0x401c) {
            self.colour(flags, r)?
        } else {
            None
        };
        let mut layer = |area, ink, oval, label| {
            if self.layers.len() >= MAX_PAINTS {
                return Err(short());
            }
            self.layers.push(Layer {
                area,
                ink,
                oval,
                label,
                clip: clip.clone(),
            });
            Ok(())
        };
        match k {
            0x4002..=0x4007 | 0x401d..=0x4035 => (),
            0x4008 => {
                self.fonts.remove(&id);
                self.brushes.remove(&id);
                match flags >> 8 {
                    1 if r.dword(4)? == 0 => {
                        self.brushes.insert(id, r.dword(8)?);
                    }
                    6 if r.float(4)? > 0.0 && (1..=1024).contains(&r.dword(20)?) => {
                        r.slice(24, r.dword(20)? as usize * 2)?;
                        self.fonts.insert(id);
                    }
                    _ => (),
                }
            }

            0x400a => {
                let n = r.dword(4)? as usize;
                if n > MAX_PAINTS {
                    return Err(short());
                }
                for i in 0..n {
                    let area = rect(r, 8 + i * if small { 8 } else { 16 }, small)?;
                    layer(place(Figure::corners(area))?, ink, false, None)?;
                }
            }
            0x400e => layer(place(Figure::corners(rect(r, 4, small)?))?, ink, true, None)?,
            0x4014 => {
                let Some(Figure::Lines(points)) = figures.get(&id) else {
                    return Err(short());
                };
                layer(place(Figure::Lines(points.clone()))?, ink, false, None)?;
            }
            0x401c => {
                if !self.fonts.contains(&id) || r.dword(4)? != u32::MAX {
                    return Err(short());
                }
                let length = r.dword(8)? as usize;
                if length > MAX_LETTERS - self.letters {
                    return Err(short());
                }
                self.letters += length;
                let value = text::utf16(r.slice(28, length * 2)?);
                let area = place(Figure::corners(rect(r, 12, false)?))?;
                layer(area, ink, false, Some(value))?;
            }
            // A picture or an unknown drawing command could cover any part.
            _ => return Err(short()),
        }
        Ok(())
    }
}

impl Beside {
    pub(in super::super) fn dc_position(&self) -> Option<usize> {
        self.grounds
            .as_ref()
            .filter(|g| g.dc)
            .map(|g| g.layers.len())
    }
    pub(in super::super) fn contrast(
        &self,
        span: Span,
        word: &str,
        ink: [u8; 3],
        position: Option<usize>,
        budget: &mut u64,
    ) -> Option<bool> {
        let g = self.grounds.as_ref().filter(|_| !self.lost)?;
        *budget = budget.checked_sub(g.layers.len() as u64)?;
        let mut found = false;
        for (i, layer) in g.layers.iter().enumerate().rev() {
            if meet(layer.area, span).is_none() {
                continue;
            }
            if !holds(layer.area, span) || !layer.clip.shows(span) {
                return None;
            }
            let colour = layer.ink?;
            if let Some(text) = &layer.label {
                if found || position.is_some() || !near(colour, ink) || text.len() != word.len() {
                    return None;
                }
                *budget = budget.checked_sub(text.len() as u64)?;
                if text != word {
                    return None;
                }
                found = true;
                continue;
            }
            if !(found || position.is_some_and(|at| i < at)) {
                return None;
            }
            if layer.oval {
                let [l, t, r, b] = layer.area;
                let x = (2. * span[0] - l - r)
                    .abs()
                    .max((2. * span[2] - l - r).abs())
                    / (r - l);
                let y = (2. * span[1] - t - b)
                    .abs()
                    .max((2. * span[3] - t - b).abs())
                    / (b - t);
                if x * x + y * y >= 1.0 {
                    return None;
                }
            }
            return Some(!near(colour, ink));
        }
        None
    }
}
