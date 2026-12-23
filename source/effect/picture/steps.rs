//! All steps for the finished picture, in the order of the original (`PostProcessLayer.Render`
//! `0x458BF0`).

use super::{
    art::Art,
    bloom::{self, Bloom},
    numbers::Numbers,
    occlusion::{Occlusion, prepare_darken},
    painter::{Bench, Depth, Input, Painter, Plan, Shot, Step},
    treatment::Treatment,
};
use bevy::{
    ecs::query::QueryData,
    prelude::*,
    render::{
        camera::ExtractedCamera,
        extract_component::DynamicUniformIndex,
        render_resource::TextureView,
        renderer::ViewQuery,
        view::{ViewDepthStencilTexture, ViewTarget},
    },
};

#[derive(Resource)]
pub struct Steps {
    occlusion: Occlusion,
    darken: Step,
    write: Step,
    fast: Quality,
    fancy: Quality,
}

/// The steps that are not the same for a "Fast" and a "Fancy" bloom.
struct Quality {
    bloom: Bloom,
    shine_and_finish: Step,
}

/// A step out of `finish.wesl`.
fn plan(name: &'static str, entry: &'static str) -> Plan {
    Plan {
        name,
        shader: "finish",
        entry,
        ..default()
    }
}

impl Quality {
    fn new(bench: &Bench, is_fast: bool) -> Self {
        Self {
            bloom: Bloom::new(bench, is_fast),
            shine_and_finish: bench.prepare(Plan {
                switches: bloom::switches(is_fast),
                reads: &[Input::Picture, Input::Stack, Input::Picture, Input::Picture],
                ..plan("add_bloom_and_finish", "shine_and_finish")
            }),
        }
    }

    fn steps(&self) -> impl Iterator<Item = &Step> {
        let own = [&self.shine_and_finish];
        self.bloom.steps().into_iter().chain(own)
    }
}

pub fn prepare(mut commands: Commands, bench: Bench) {
    commands.insert_resource(Steps {
        occlusion: Occlusion::new(&bench),
        darken: prepare_darken(&bench, 1),
        write: bench.prepare(plan("light_to_written_colours", "write")),
        fast: Quality::new(&bench, true),
        fancy: Quality::new(&bench, false),
    });
}

impl Steps {
    fn are_ready(&self, painter: &Painter) -> bool {
        let mut others = [&self.fast, &self.fancy]
            .into_iter()
            .flat_map(Quality::steps);
        painter.is_ready(&self.write) && others.all(|step| painter.is_ready(step))
    }
}

/// The colour behind everything else gets into the picture as light, whatever the materials write.
/// So where they write their colours as they are, it has to look like such a light.
pub fn fill_with_written_colours(
    mut eyes: Query<(&mut ExtractedCamera, &Treatment)>,
    everywhere: Res<ClearColor>,
) {
    for (mut camera, treatment) in &mut eyes {
        let color = match camera.clear_color {
            _ if treatment.holds_light => continue,
            ClearColorConfig::None => continue,
            ClearColorConfig::Default => everywhere.0,
            ClearColorConfig::Custom(color) => color,
        };
        let [red, green, blue, alpha] = color.to_srgba().to_f32_array();
        let written = Color::linear_rgba(red, green, blue, alpha);
        camera.clear_color = ClearColorConfig::Custom(written);
    }
}

/// A camera and what it has drawn.
#[derive(QueryData)]
pub struct Eye {
    target: &'static ViewTarget,
    depth: &'static ViewDepthStencilTexture,
    msaa: &'static Msaa,
    treatment: &'static Treatment,
    numbers: &'static DynamicUniformIndex<Numbers>,
}

impl<'a> EyeItem<'a, '_> {
    fn shot(&self) -> Option<Shot<'a>> {
        let size = self.target.main_texture().size();
        let depth = self.depth.attachment.depth_stencil_views();
        Some(Shot {
            target: self.target,
            depth: Depth {
                view: depth.depth_only_view()?,
                is_multisampled: self.msaa.samples() > 1,
            },
            camera: self.numbers.index(),
            size: UVec2::new(size.width, size.height),
        })
    }
}

/// Between the opaque things and the translucent ones.
pub fn darken_corners(view: ViewQuery<Eye>, steps: Res<Steps>, mut painter: Painter) {
    let eye = view.into_inner();
    let Some(shot) = eye.shot() else {
        return;
    };
    let is_ready = steps.occlusion.is_ready(&painter) && painter.is_ready(&steps.darken);
    if !eye.treatment.has_occlusion || !is_ready {
        return;
    }
    painter.time("occlusion", |painter| {
        let found = steps.occlusion.find(painter, &shot);
        let inputs = [&found.openness, &found.distances];
        let picture = shot.target.get_color_attachment();
        painter.draw_over(&steps.darken, shot.camera, &inputs, picture);
    });
}

/// The original's pictures, as soon as they are there.
struct Pictures {
    noise: TextureView,
    dirt: TextureView,
}

impl Pictures {
    fn of(Art(art): &Art, painter: &Painter) -> Option<Self> {
        Some(Self {
            noise: painter.image(&art.noise)?,
            dirt: painter.image(&art.dirt)?,
        })
    }
}

/// Everything that comes after the last thing has been drawn into the picture.
pub fn develop(view: ViewQuery<Eye>, steps: Res<Steps>, art: Res<Art>, mut painter: Painter) {
    let eye = view.into_inner();
    let Some(shot) = eye.shot() else {
        return;
    };
    let picture = shot.target.main_texture_view();
    let art = Pictures::of(&art, &painter);
    let (Some(art), true) = (art, steps.are_ready(&painter)) else {
        // At the start of the program. A picture without all this would be far too bright.
        painter.blacken(picture);
        return;
    };
    steps.develop(&mut painter, &shot, eye.treatment, &art);
}

impl Steps {
    fn develop(&self, painter: &mut Painter, shot: &Shot, treatment: &Treatment, art: &Pictures) {
        let quality = if treatment.is_fancy {
            &self.fancy
        } else {
            &self.fast
        };
        if treatment.holds_light {
            painter.time("light_to_written_colours", |painter| {
                painter.replace(&self.write, shot, &[]);
            });
        }
        let glow = painter.time("bloom", |painter| quality.bloom.draw(painter, shot));
        let additions = [&art.noise, &glow, &art.dirt];
        painter.time("finish_picture", |painter| {
            painter.replace(&quality.shine_and_finish, shot, &additions);
        });
    }
}
