//! Smaller copies of pictures (mipmaps), for pictures that show far smaller than they are.

use super::canvas::PICTURE_FORMAT;
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// Makes a picture of the interface out of its pixels and adds copies of half the size, a quarter
/// and so on. Unity looks into the one that fits best, not between two of them (`m_FilterMode` 1).
pub fn with_smaller_copies(pixels: Vec<u8>, width: u32, height: u32) -> Image {
    let mut image = with_copies(pixels, [width, height], PICTURE_FORMAT, u32::MAX, average);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mipmap_filter: ImageFilterMode::Nearest,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// The same for a square picture that has one number for each pixel, with only so many copies.
pub fn numbers_with_smaller_copies(numbers: Vec<u8>, size: usize, copies: u32) -> Image {
    let size = [size as u32; 2];
    with_copies(numbers, size, TextureFormat::R8Unorm, copies, |four| {
        let sum: u32 = four.iter().map(|&[number]| u32::from(number)).sum();
        [(sum / 4) as u8]
    })
}

/// The same for the texture of a surface, whose channels have nothing to do with each other.
/// Unity averages its pixels as they are written.
pub fn texture_with_smaller_copies<const CHANNELS: usize>(
    pixels: Vec<u8>,
    size: [u32; 2],
    format: TextureFormat,
) -> Image {
    with_copies(pixels, size, format, u32::MAX, means::<CHANNELS>)
}

fn with_copies<const CHANNELS: usize>(
    mut pixels: Vec<u8>,
    size: [u32; 2],
    format: TextureFormat,
    most: u32,
    mean: impl Fn([[u8; CHANNELS]; 4]) -> [u8; CHANNELS],
) -> Image {
    let [mut columns, mut rows] = size.map(|side| side as usize);
    let mut start = 0;
    let mut copies = 0;
    while columns.min(rows) > 1 && copies < most {
        let source = start;
        start = pixels.len();
        let row_length = columns;
        (columns, rows) = (columns / 2, rows / 2);
        for y in 0..rows {
            for x in 0..columns {
                let corner = source + CHANNELS * (2 * y * row_length + 2 * x);
                let below = corner + CHANNELS * row_length;
                let four = [corner, corner + CHANNELS, below, below + CHANNELS];
                let four = four.map(|at| std::array::from_fn(|channel| pixels[at + channel]));
                pixels.extend(mean(four));
            }
        }
        copies += 1;
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = 1 + copies;
    image.sampler = ImageSampler::linear();
    image.data = Some(pixels);
    image
}

fn means<const CHANNELS: usize>(pixels: [[u8; CHANNELS]; 4]) -> [u8; CHANNELS] {
    std::array::from_fn(|channel| {
        let sum: u32 = pixels.iter().map(|pixel| u32::from(pixel[channel])).sum();
        ((sum + 2) / 4) as u8
    })
}

/// Colours of transparent pixels only count when there are no others.
fn average(pixels: [[u8; 4]; 4]) -> [u8; 4] {
    let cover: u32 = pixels.iter().map(|pixel| u32::from(pixel[3])).sum();
    let mut result = [0; 4];
    for (channel, value) in result.iter_mut().take(3).enumerate() {
        let sum = |weight: fn(&[u8; 4]) -> u32| -> u32 {
            pixels
                .iter()
                .map(|pixel| u32::from(pixel[channel]) * weight(pixel))
                .sum()
        };
        let weighted = sum(|pixel| u32::from(pixel[3]));
        *value = weighted.checked_div(cover).unwrap_or(sum(|_| 1) / 4) as u8;
    }
    result[3] = (cover / 4) as u8;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_copies_keep_the_colour_at_the_edge_of_a_shape() {
        let red = [200, 0, 0, 255];
        let nothing = [0, 0, 0, 0];
        assert_eq!(average([red, nothing, red, nothing]), [200, 0, 0, 127]);
        assert_eq!(average([nothing; 4]), nothing);
        assert_eq!(average([[90, 0, 0, 0]; 4]), [90, 0, 0, 0]);
        let image = with_smaller_copies([red; 16].concat(), 4, 4);
        assert_eq!(image.texture_descriptor.mip_level_count, 3);
        assert_eq!(image.data.expect("pixels").len(), 4 * (16 + 4 + 1));
    }

    #[test]
    fn smaller_copies_of_numbers_are_their_means() {
        let numbers = vec![0, 4, 8, 8, 4, 8, 8, 8, 1, 1, 1, 1, 1, 1, 1, 1];
        let image = numbers_with_smaller_copies(numbers, 4, 2);
        assert_eq!(image.texture_descriptor.mip_level_count, 3);
        assert_eq!(image.data.expect("numbers")[16..], [4, 8, 1, 1, 3]);
    }

    /// The opacity of a surface says nothing about how much its colour counts.
    #[test]
    fn smaller_copies_of_textures_are_means_too() {
        let pixels = [[200, 0, 10, 255], [0; 4], [200, 0, 10, 255], [0, 0, 11, 0]];
        let format = TextureFormat::Rgba8Unorm;
        let image = texture_with_smaller_copies::<4>(pixels.concat(), [2, 2], format);
        assert_eq!(image.texture_descriptor.mip_level_count, 2);
        assert_eq!(image.data.expect("pixels")[16..], [100, 0, 8, 128]);
    }
}
