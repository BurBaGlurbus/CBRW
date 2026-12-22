//! Smaller copies of pictures (mipmaps), for pictures that show far smaller than they are.

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// Makes a picture out of its pixels and adds copies of half the size, a quarter and so on.
pub fn with_smaller_copies(mut pixels: Vec<u8>, width: u32, height: u32) -> Image {
    let (mut columns, mut rows) = (width as usize, height as usize);
    let mut start = 0;
    let mut copies = 1;
    while columns.min(rows) > 1 {
        let source = start;
        start = pixels.len();
        let row_length = columns;
        (columns, rows) = (columns / 2, rows / 2);
        for y in 0..rows {
            for x in 0..columns {
                let corner = source + 4 * (2 * y * row_length + 2 * x);
                let below = corner + 4 * row_length;
                let four = [corner, corner + 4, below, below + 4];
                let average = average(
                    four.map(|at| [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]),
                );
                pixels.extend(average);
            }
        }
        copies += 1;
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = copies;
    image.sampler = ImageSampler::linear();
    image.data = Some(pixels);
    image
}

/// The same for a square picture that has one number for each pixel, with only so many copies.
pub fn numbers_with_smaller_copies(mut numbers: Vec<u8>, size: usize, copies: u32) -> Image {
    let (mut length, mut start) = (size, 0);
    for _ in 0..copies {
        let (source, row_length) = (start, length);
        start = numbers.len();
        length /= 2;
        for y in 0..length {
            for x in 0..length {
                let corner = source + 2 * y * row_length + 2 * x;
                let below = corner + row_length;
                let four = [corner, corner + 1, below, below + 1];
                let sum: u32 = four.iter().map(|&at| u32::from(numbers[at])).sum();
                numbers.push((sum / 4) as u8);
            }
        }
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = 1 + copies;
    image.sampler = ImageSampler::linear();
    image.data = Some(numbers);
    image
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
}
