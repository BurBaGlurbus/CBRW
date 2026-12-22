//! 1:1 port of Crab Game's `Custom/Grass Geometry Shader 3` (`sharedassets3.assets#36`).
//!
//! Used by `level3` (Desert - `DesertGrass`, 9,941 points -> 39,764 blades) and
//! `level4` (Plains - `GreenGrass`, 16,422 points -> 65,688 blades).
//!
//! Each `MeshTopology.Points` vertex expands into a 4-blade clump (`(1 - 0.25*i) * _Rad`)
//! of 5-segment pinched-root curved spearhead blades matching the disassembled DXBC geometry
//! shader (`dcl_maxout 51`, 11 verts / 9 tris per blade). Dynamic wind sway, interactive
//! player trample (`_PositionMoving`), distance LOD (`_MinDist.._MaxDist`), directional
//! shadows, Gamma-space lighting, and scene fog execute live in `grass.wesl`.

use std::f32::consts::TAU;
use std::fs;
use std::path::Path;

use avian3d::prelude::Position;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use serde::Deserialize;

use fps_controller::controller::FpsController;

const FLOATS_PER_POINT: usize = 11; // pos(3) + norm(3) + uv(2) + col(3)
const BLADES_PER_POINT: usize = 4;
const SEGMENTS_PER_BLADE: usize = 5;
const VERTS_PER_BLADE: usize = SEGMENTS_PER_BLADE * 2 + 1; // 11
const INDICES_PER_BLADE: usize = (SEGMENTS_PER_BLADE - 1) * 6 + 3; // 27 (9 tris)

#[derive(Deserialize, Clone)]
pub struct MapGrassField {
    #[allow(dead_code)]
    #[serde(default)]
    pub name: String,
    pub offset: usize,
    pub count: usize,
    pub bottom_color: [f32; 3],
    pub top_color: [f32; 3],
    pub grass_height: f32,
    pub grass_width: f32,
    pub random_height: f32,
    pub blade_curve: f32,
    pub blade_forward: f32,
    pub rad: f32,
    pub wind_speed: f32,
    pub wind_strength: f32,
    pub ambient_strength: f32,
    pub min_dist: f32,
    pub max_dist: f32,
    pub radius: f32,
    pub strength: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct CrabGrassMaterial {
    #[uniform(0)]
    pub bottom_ambient: Vec4,
    #[uniform(1)]
    pub top_rad: Vec4,
    #[uniform(2)]
    pub wind_player: Vec4,
    #[uniform(3)]
    pub lod_sun_rg: Vec4,
    #[uniform(4)]
    pub sun_b_ambient: Vec4,
    #[uniform(5)]
    pub player_pos_fmode: Vec4,
    #[uniform(6)]
    pub fog_params: Vec4,
    #[uniform(7)]
    pub fog_color: Vec4,
}

impl Material for CrabGrassMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/grass.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/grass.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/grass_prepass.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }
    fn enable_prepass() -> bool {
        // Write live swaying grass blades into DepthPrepass & NormalPrepass (matching Unity's
        // `_CameraDepthTexture`) so SSAO darkens dense grass clump roots and ground crevices 1:1.
        true
    }
    fn enable_shadows() -> bool {
        true
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// Marker component tagging live grass entities so we can update `_PositionMoving` each frame.
#[derive(Component)]
pub struct GrassFieldMarker;

#[derive(Clone, Copy)]
pub struct GrassLightingContext {
    pub sun_color_gamma: [f32; 3],
    pub ambient_gamma: [f32; 3],
    pub shadow_strength: f32,
    pub fog_mode: f32,
    pub fog_density: f32,
    pub fog_start: f32,
    pub fog_end: f32,
    pub fog_linear: Vec3,
    pub initial_player_pos: Vec3,
}

fn fract_pos(x: f32) -> f32 {
    x - x.floor()
}

fn grass_hash(p: Vec3) -> f32 {
    let d = p.dot(Vec3::new(12.9898, 78.233, 53.539));
    fract_pos(d.sin() * 43758.5453)
}

/// Expand raw point-cloud records from `grass.bin` into a single pre-baked Bevy `Mesh`
/// matching the exact 4-blade clump / 5-segment pinched-root spearhead geometry of
/// `Custom/Grass Geometry Shader 3`.
fn build_grass_mesh(points: &[f32], field: &MapGrassField) -> Mesh {
    let n_pts = field.count;
    let total_blades = n_pts * BLADES_PER_POINT;
    let total_verts = total_blades * VERTS_PER_BLADE;
    let total_inds = total_blades * INDICES_PER_BLADE;

    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(total_verts);
    let mut uvs_b: Vec<[f32; 2]> = Vec::with_capacity(total_verts);
    let mut tangents: Vec<[f32; 4]> = Vec::with_capacity(total_verts);
    let mut colors: Vec<[f32; 4]> = Vec::with_capacity(total_verts);
    let mut indices: Vec<u32> = Vec::with_capacity(total_inds);

    let curve = field.blade_curve.max(0.01);
    let min_h = (1.0 - field.random_height).max(0.1);
    let max_h = 1.0 + field.random_height;

    for p_idx in 0..n_pts {
        let base = (field.offset + p_idx) * FLOATS_PER_POINT;
        if base + FLOATS_PER_POINT > points.len() {
            break;
        }
        let pos = Vec3::new(points[base], points[base + 1], points[base + 2]);
        let uv_x = points[base + 6];
        let uv_y = points[base + 7];
        let col = [points[base + 8], points[base + 9], points[base + 10], 1.0];

        // Exact GS lines 48-52 & 88-96
        let rand1 = grass_hash(Vec3::new(pos.y, pos.y, pos.z));
        let forward = rand1 * field.blade_forward;
        let rand2 = grass_hash(pos);
        let height_mult = rand2.clamp(min_h, max_h);
        let blade_height = (field.grass_height * uv_y) * height_mult;
        let blade_width = field.grass_width * uv_x;
        let base_width = blade_width * 0.3;

        for i in 0..BLADES_PER_POINT {
            let fi = i as f32;
            let angle = rand2 * TAU + fi;
            let (s, c) = angle.sin_cos();
            let t1 = 1.0 - c;

            // Exact GS lines 109-118 tilted AngleAxis rotation matrix:
            //   row0 (r9)  = ( c,        0.1 * s,     s           )
            //   row1 (r7)  = (-0.1 * s,  1.0,        -0.1 * t1    )
            //   row2 (r10) = (-s,       -0.1 * t1,    c + 0.01*t1 )
            let row0 = Vec3::new(c, 0.1 * s, s);
            let row1 = Vec3::new(-0.1 * s, 1.0, -0.1 * t1);
            let row2 = Vec3::new(-s, -0.1 * t1, c + 0.01 * t1);
            let rot = |v: Vec3| Vec3::new(row0.dot(v), row1.dot(v), row2.dot(v));

            let radius_offset = (1.0 - 0.25 * fi) * field.rad;
            let face_nrm = rot(Vec3::Z).normalize_or(Vec3::Y).to_array();
            let tangent_data = [pos.x, pos.y, pos.z, fi];
            // Pack blade index `fi` (0..3) into vertex color alpha so `grass.wesl` and
            // `grass_prepass.wesl` share bit-for-bit identical LOD & wind displacement!
            let blade_col = [col[0], col[1], col[2], fi];

            let v_start = positions.len() as u32;

            // 5 segment rows (j = 0..5, t = 0.0, 0.2, 0.4, 0.6, 0.8), 2 verts per row
            for j in 0..SEGMENTS_PER_BLADE {
                let t = j as f32 * 0.2;
                let local_y = blade_height * t;
                let half_w = if j == 0 {
                    base_width
                } else {
                    blade_width * (1.0 - t)
                };
                let local_z = if j == 0 {
                    radius_offset
                } else {
                    forward * t.powf(curve) + radius_offset
                };

                let p_left = pos + rot(Vec3::new(half_w, local_y, local_z));
                let p_right = pos + rot(Vec3::new(-half_w, local_y, local_z));

                positions.push(p_left.to_array());
                normals.push(face_nrm);
                uvs.push([0.0, t]);
                uvs_b.push([pos.x, pos.z]);
                tangents.push(tangent_data);
                colors.push(blade_col);

                positions.push(p_right.to_array());
                normals.push(face_nrm);
                uvs.push([1.0, t]);
                uvs_b.push([pos.x, pos.z]);
                tangents.push(tangent_data);
                colors.push(blade_col);
            }

            // Pointed tip vertex (t = 1.0)
            let p_tip = pos + rot(Vec3::new(0.0, blade_height, forward + radius_offset));
            positions.push(p_tip.to_array());
            normals.push(face_nrm);
            uvs.push([0.5, 1.0]);
            uvs_b.push([pos.x, pos.z]);
            tangents.push(tangent_data);
            colors.push(blade_col);

            // Triangle strip -> TriangleList (4 quads + 1 tip triangle = 9 tris)
            for j in 0..(SEGMENTS_PER_BLADE - 1) {
                let r0 = v_start + (j as u32) * 2;
                let r1 = r0 + 2;
                indices.extend_from_slice(&[r0, r0 + 1, r1, r0 + 1, r1 + 1, r1]);
            }
            let top_row = v_start + ((SEGMENTS_PER_BLADE - 1) as u32) * 2;
            let tip = top_row + 2;
            indices.extend_from_slice(&[top_row, top_row + 1, tip]);
        }
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_indices(Indices::U32(indices));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uvs_b);
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// Spawn all geometry-grass fields for a map from `grass.bin`.
pub fn spawn_grass_fields<M: Component + Clone>(
    dir: &Path,
    fields: &[MapGrassField],
    ctx: GrassLightingContext,
    marker: M,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    grass_mats: &mut Assets<CrabGrassMaterial>,
) {
    if fields.is_empty() {
        return;
    }
    let Ok(bytes) = fs::read(dir.join("grass.bin")) else {
        return;
    };
    let points: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();

    for field in fields {
        if field.count == 0 {
            continue;
        }
        let mesh = build_grass_mesh(&points, field);
        let mat = grass_mats.add(CrabGrassMaterial {
            bottom_ambient: Vec4::new(
                field.bottom_color[0],
                field.bottom_color[1],
                field.bottom_color[2],
                field.ambient_strength,
            ),
            top_rad: Vec4::new(
                field.top_color[0],
                field.top_color[1],
                field.top_color[2],
                field.rad,
            ),
            wind_player: Vec4::new(
                field.wind_speed,
                field.wind_strength,
                field.radius,
                field.strength,
            ),
            lod_sun_rg: Vec4::new(
                field.min_dist,
                field.max_dist,
                ctx.sun_color_gamma[0],
                ctx.sun_color_gamma[1],
            ),
            sun_b_ambient: Vec4::new(
                ctx.sun_color_gamma[2],
                ctx.ambient_gamma[0],
                ctx.ambient_gamma[1],
                ctx.ambient_gamma[2],
            ),
            player_pos_fmode: Vec4::new(
                ctx.initial_player_pos.x,
                ctx.initial_player_pos.y,
                ctx.initial_player_pos.z,
                ctx.fog_mode,
            ),
            fog_params: Vec4::new(
                ctx.fog_density,
                ctx.fog_start,
                ctx.fog_end,
                ctx.shadow_strength,
            ),
            fog_color: Vec4::new(ctx.fog_linear.x, ctx.fog_linear.y, ctx.fog_linear.z, 0.0),
        });
        commands.spawn((
            marker.clone(),
            GrassFieldMarker,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat),
        ));
    }
}

/// Feed live player world position into `_PositionMoving` and elapsed time into `fog_color.w`
/// so both forward blades and cast grass shadows sway in wind and bend around the player 1:1.
pub fn update_grass_player_position(
    time: Res<Time>,
    player: Query<&Position, With<FpsController>>,
    fields: Query<&MeshMaterial3d<CrabGrassMaterial>, With<GrassFieldMarker>>,
    mut grass_mats: ResMut<Assets<CrabGrassMaterial>>,
) {
    let t = time.elapsed_secs();
    let feet = player.single().ok().map(|p| p.0 - Vec3::Y * 0.6);
    for handle in &fields {
        if let Some(mut mat) = grass_mats.get_mut(&handle.0) {
            if let Some(f) = feet {
                mat.player_pos_fmode.x = f.x;
                mat.player_pos_fmode.y = f.y;
                mat.player_pos_fmode.z = f.z;
            }
            mat.fog_color.w = t;
        }
    }
}
