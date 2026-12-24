// SPDX-License-Identifier: Zlib

//! The expected values come from `compress2` of zlib 1.2.12 at level 6.

use super::*;

fn random(length: usize, mut seed: u32, limit: u32) -> Vec<u8> {
    (0..length)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 16) % limit) as u8
        })
        .collect()
}

#[test]
fn short_inputs() {
    assert_eq!(compress(b""), [0x78, 0x9c, 3, 0, 0, 0, 0, 1]);
    assert_eq!(compress(b"a"), [0x78, 0x9c, 0x4b, 4, 0, 0, 0x62, 0, 0x62]);
    assert_eq!(
        compress(b"abcabcabcabc"),
        [
            0x78, 0x9c, 0x4b, 0x4c, 0x4a, 0x4e, 0x84, 0x21, 0, 0x1d, 0xe0, 4, 0x99
        ]
    );
}

#[test]
fn long_inputs_match_zlib() {
    let words = ["alpha", "beta", "gamma", "delta", " ", "\n", "wii", "load"];
    let mut text: Vec<u8> = random(300_000, 7, 8)
        .iter()
        .flat_map(|&n| words[usize::from(n)].bytes())
        .collect();
    text.truncate(300_000);
    // Runs, matches across window slides, stored blocks and many short codes.
    let cases = [
        (vec![0; 200_000], 217, 0xe759_08ff),
        (text, 53_415, 0x8753_1063),
        (random(70_000, 1, 256), 70_031, 0x3d95_ad8e),
        (random(120_000, 3, 5), 41_041, 0xe1be_8ea5),
    ];
    for (data, length, checksum) in cases {
        let out = compress(&data);
        assert_eq!((out.len(), adler32(&out)), (length, checksum));
    }
}
