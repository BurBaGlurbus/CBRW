//! The depth of field of the menu and the win screen (`DepthOfFieldRenderer.Render` `0x80C240`,
//! profile "LobbyPP").

use super::painter::{Bench, Input, Painter, Plan, Shot, Step};
use bevy::{prelude::*, shader::ShaderDefVal};

pub struct Focus {
    /// For pictures with one sample per pixel, and with several.
    measure: [Step; 2],
    shrink: Step,
    blur: Step,
    soften: Step,
    combine: Step,
}

impl Focus {
    pub fn new(bench: &Bench) -> Self {
        let plan = |name, entry, reads| Plan {
            name,
            shader: "focus",
            entry,
            reads,
            ..default()
        };
        let measure = |is_multisampled, reads| {
            let switches = vec![ShaderDefVal::Bool(
                "IS_MULTISAMPLED".into(),
                is_multisampled,
            )];
            bench.prepare(Plan {
                switches,
                ..plan("measure_blur", "measure", reads)
            })
        };
        const PICTURE: Input = Input::Picture;
        Self {
            measure: [
                measure(false, &[PICTURE, Input::Depth]),
                measure(true, &[PICTURE, Input::DepthSamples]),
            ],
            shrink: bench.prepare(plan("shrink_for_blur", "shrink", &[PICTURE])),
            blur: bench.prepare(plan("blur", "blur", &[PICTURE])),
            soften: bench.prepare(plan("soften_blur", "soften", &[PICTURE])),
            combine: bench.prepare(plan("combine_blur", "combine", &[PICTURE; 2])),
        }
    }

    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        let others = [&self.shrink, &self.blur, &self.soften, &self.combine];
        self.measure.iter().chain(others)
    }

    pub fn draw(&self, painter: &mut Painter, shot: &Shot) {
        let camera = shot.camera;
        let half = (shot.size / 2).max(UVec2::ONE);
        let measured = painter.canvas("measured_blur", shot.size);
        let [small, discs, soft] =
            ["small_picture", "discs", "soft_discs"].map(|name| painter.canvas(name, half));
        let measure = &self.measure[usize::from(shot.depth.is_multisampled)];
        let inputs = [shot.target.main_texture_view(), shot.depth.view];
        painter.draw(measure, camera, &inputs, &measured);
        painter.draw(&self.shrink, camera, &[&measured], &small);
        painter.draw(&self.blur, camera, &[&small], &discs);
        painter.draw(&self.soften, camera, &[&discs], &soft);
        let picture = shot.target.post_process_write();
        painter.draw(
            &self.combine,
            camera,
            &[&measured, &soft],
            picture.destination,
        );
    }
}
