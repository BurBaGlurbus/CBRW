// What Unity's shader "Standard" knows of a surface beyond Bevy's material (`Shine` in `mod.rs`),
// and the way from a thing to its material.
//
// Where the graphics card can do it, all materials lie in one table ("bindless"). Then things with
// the same mesh are drawn at once, even when each has colours of its own like the clothes of 40
// players.

import bevy_pbr::render::{mesh_bindings::mesh, pbr_bindings, pbr_types::StandardMaterial};

@if(BINDLESS)
import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};

@if(BINDLESS)
enable wgpu_binding_array;

struct Shine {
    // `_SpecColor` of the "Specular setup", which has no metal.
    specular: vec4<f32>,
    has_specular: u32,
    is_dull: u32,
    mix: u32,
    relief: f32,
    occlusion: f32,
    height: f32,
}

@if(BINDLESS) {
// Where the two things of a material are that Bevy's does not have.
struct Places {
    numbers: u32,
    lamps: u32,
}
struct Lamps {
    rows: array<vec4<f32>>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> places: array<Places>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> all_numbers: array<Shine>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<storage> all_lamps: binding_array<Lamps>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> numbers: Shine;
@group(constants::MATERIAL_BIND_GROUP) @binding(51) var<storage> lamps: array<vec4<f32>>;
}

// `Mix` in `mod.rs`.
const GLASS: u32 = 1u;
const VEIL: u32 = 3u;
const ADDED: u32 = 4u;

// What everything that is no metal reflects from the front.
const PLAIN_REFLECTION: f32 = 0.220916301;

// The row of the table for a thing that is drawn.
fn row_of(instance: u32) -> u32 {
    return mesh[instance].material_and_lightmap_bind_group_slot & 0xffffu;
}

fn base_of(instance: u32) -> StandardMaterial {
@if(BINDLESS)
    return pbr_bindings::material_array[pbr_bindings::material_indices[row_of(instance)].material];
@else
    return pbr_bindings::material;
}

fn shine_of(instance: u32) -> Shine {
@if(BINDLESS)
    return all_numbers[places[row_of(instance)].numbers];
@else
    return numbers;
}

// Which lamps shine on a thing, for `lamp_row`.
fn lamps_of(instance: u32) -> u32 {
@if(BINDLESS)
    return places[row_of(instance)].lamps;
@else
    return 0u;
}

// A row of `table` in `mod.rs`.
fn lamp_row(found: u32, row: u32) -> vec4<f32> {
@if(BINDLESS)
    return all_lamps[found].rows[row];
@else
    return lamps[row];
}

@if(BINDLESS)
fn look_up(picture: u32, filter_of_it: u32, uv: vec2<f32>) -> vec4<f32> {
    return textureSample(
        bindless_textures_2d[picture], bindless_samplers_filtering[filter_of_it], uv);
}

fn color_at(instance: u32, uv: vec2<f32>) -> vec4<f32> {
@if(BINDLESS) {
    let found = pbr_bindings::material_indices[row_of(instance)];
    return look_up(found.base_color_texture, found.base_color_sampler, uv);
}
@else
    return textureSample(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, uv);
}

fn height_at(instance: u32, uv: vec2<f32>) -> f32 {
@if(BINDLESS) {
    let found = pbr_bindings::material_indices[row_of(instance)];
    return look_up(found.depth_map_texture, found.depth_map_sampler, uv).r;
}
@else
    return textureSample(pbr_bindings::depth_map_texture, pbr_bindings::depth_map_sampler, uv).r;
}

// How far a relief leans to the right and upwards.
fn lean_at(instance: u32, uv: vec2<f32>) -> vec2<f32> {
@if(BINDLESS) {
    let found = pbr_bindings::material_indices[row_of(instance)];
    return 2.0 * look_up(found.normal_map_texture, found.normal_map_sampler, uv).rg - 1.0;
}
@else
    return 2.0 * textureSample(
        pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, uv).rg - 1.0;
}

// The metal and the smoothness.
fn sheen_at(instance: u32, uv: vec2<f32>) -> vec2<f32> {
@if(BINDLESS) {
    let found = pbr_bindings::material_indices[row_of(instance)];
    return look_up(
        found.metallic_roughness_texture, found.metallic_roughness_sampler, uv).ra;
}
@else
    return textureSample(pbr_bindings::metallic_roughness_texture,
        pbr_bindings::metallic_roughness_sampler, uv).ra;
}

// How much of its surroundings a place sees.
fn open_at(instance: u32, uv: vec2<f32>) -> f32 {
@if(BINDLESS) {
    let found = pbr_bindings::material_indices[row_of(instance)];
    return look_up(found.occlusion_texture, found.occlusion_sampler, uv).r;
}
@else
    return textureSample(pbr_bindings::occlusion_texture, pbr_bindings::occlusion_sampler, uv).r;
}
