//! Covers that let a part of the light through. One of them leaves a text to be read, and many of them
//! do not.
use super::light::Shade;
use super::{Ground, Near, Run, Walk, GLYPH, SAME};

/// What lies over a run and lets a part of the light through.
pub(super) struct Veil {
    /// How far any of its points can still be from what lies under it.
    left: f32,
    /// The same for each point, as far as they were looked at.
    light: Option<Vec<[f32; 9]>>,
    /// The paints since then.
    over: Vec<usize>,
}

impl Run {
    /// How far its letters are from a ground.
    fn contrast(&self, under: Shade) -> f32 {
        let marks = self.marks.iter().map(|mark| under.contrast(mark));
        marks.fold(0.0, f32::max)
    }
}

impl Walk<'_> {
    /// Note a paint that lets a part of the light through. The points of a text are
    /// looked at once so many of them lie over it that they could hide it.
    pub(super) fn veil(&mut self, paint: usize, through: f32) {
        self.note_runs();
        for index in self.runs_under(&self.paints[paint]) {
            let known = self.runs[index].veil.take();
            let mut veil = known.unwrap_or_else(|| {
                Box::new(Veil {
                    left: self.most_contrast(index),
                    light: None,
                    over: Vec::new(),
                })
            });
            veil.left *= through;
            veil.over.push(paint);
            if veil.left <= SAME {
                self.look_through(index, &mut veil);
            }
            self.runs[index].veil = Some(veil);
        }
    }

    /// Take away the points of a run of which its covers leave nothing to see. If that
    /// takes too long, the text counts as seen.
    fn look_through(&mut self, index: usize, veil: &mut Veil) {
        let run = &self.runs[index];
        veil.left = 1.0;
        let over = std::mem::take(&mut veil.over);
        let long: usize = over.iter().map(|paint| self.paints[*paint].points()).sum();
        let most = self.patience.get() / 4;
        if long > most || !self.may(long) {
            return;
        }
        let over = over.into_iter().map(|paint| &self.paints[paint]);
        let over: Vec<_> = over.map(|paint| Near::of(paint, &run.core)).collect();
        let points: usize = over.iter().map(|near| 1 + near.paint().points()).sum();
        let work = run.count * (GLYPH + 9 * points);
        if work > most || !self.may(work) {
            return;
        }
        let light = veil.light.take();
        let mut light = light.unwrap_or_else(|| self.contrast(index));
        for (light, spots) in light.iter_mut().zip(self.spots(index)) {
            for (light, spot) in light.iter_mut().zip(spots) {
                let over = over.iter().map(Near::paint);
                let over = over.filter(|paint| paint.holds(spot));
                *light = over.fold(*light, |light, paint| light * paint.through());
            }
        }
        veil.left = light.iter().flatten().copied().fold(0.0, f32::max);
        let free = light.iter().map(|light| {
            let light = light.iter().enumerate();
            light.fold(0, |free, (i, light)| free | u16::from(*light > SAME) << i)
        });
        let free: Vec<_> = free.collect();
        veil.light = Some(light);
        self.leave(index, &free);
    }

    /// How far the points of a run are from what lies under them.
    fn contrast(&self, index: usize) -> Vec<[f32; 9]> {
        let run = &self.runs[index];
        let mut light = vec![[1.0; 9]; run.count];
        if run.kind.coloured(self.doc) || !self.may(run.count * GLYPH) {
            return light;
        }
        let ground = self.ground_before(index);
        let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
        if self.may(run.count * 9 * points) {
            for (light, spots) in light.iter_mut().zip(self.spots(index)) {
                *light = spots.map(|spot| run.contrast(ground.shade(spot)));
            }
        }
        light
    }

    /// The most of it that the paints under the run allow, wherever they lie.
    fn most_contrast(&self, index: usize) -> f32 {
        let run = &self.runs[index];
        if run.kind.coloured(self.doc) {
            return 1.0;
        }
        let ground = self.ground_before(index);
        let paints: Vec<_> = ground.paints().collect();
        let shade = paints.into_iter().rev().fold(Shade::PAPER, |shade, paint| {
            let painted = shade.under(&paint.mark);
            match paint.covers(&run.core) {
                true => painted,
                false => painted.join(shade),
            }
        });
        run.contrast(shade)
    }

    /// What was painted under a run before it.
    fn ground_before(&self, index: usize) -> Ground<'_> {
        let run = &self.runs[index];
        let Ground(mut ground) = self.ground(&run.core);
        ground.retain(|(turn, _)| *turn < Ground::after(run.above));
        Ground(ground)
    }
}
