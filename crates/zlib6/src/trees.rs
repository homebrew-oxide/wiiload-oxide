// SPDX-License-Identifier: Zlib
// Copyright (C) 1995-2023 Jean-loup Gailly and Mark Adler
//
// Altered version: a Rust port of trees.c.

use crate::{MAX_MATCH, MIN_MATCH};

const LITERALS: usize = 256;
const END_BLOCK: usize = 256;
const L_CODES: usize = 286;
const D_CODES: usize = 30;
const BL_CODES: usize = 19;
const HEAP_SIZE: usize = 2 * L_CODES + 1;
const MAX_BITS: usize = 15;
const SYMBOLS: usize = (1 << 14) - 1;

const EXTRA_LENGTH: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const EXTRA_DISTANCE: [u8; D_CODES] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const EXTRA_BL: [u8; BL_CODES] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];
const BL_ORDER: [usize; BL_CODES] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The first value of each code, from the number of extra bits of the codes.
fn bases<const N: usize>(extra: &[u8; N]) -> [usize; N] {
    let mut next = 0;
    std::array::from_fn(|code| {
        let base = next;
        next += 1 << extra[code];
        base
    })
}

/// A code and its bit length.
#[derive(Clone, Copy, Default)]
struct Code {
    code: u16,
    len: u8,
}

fn generate_codes(codes: &mut [Code], count: &[u16; MAX_BITS + 1]) {
    let mut next = [0u16; MAX_BITS + 1];
    let mut code = 0;
    for bits in 1..=MAX_BITS {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    for entry in codes.iter_mut().filter(|entry| entry.len != 0) {
        let len = usize::from(entry.len);
        entry.code = next[len].reverse_bits() >> (16 - len);
        next[len] += 1;
    }
}

struct Tree {
    codes: Vec<Code>,
    /// Highest symbol with a frequency.
    max_code: usize,
}

/// Lengths of the static code of a symbol, `None` for the bit length code.
type StaticLengths = Option<fn(usize) -> u8>;

fn static_literal_len(symbol: usize) -> u8 {
    match symbol {
        0..=143 => 8,
        144..=255 => 9,
        256..=279 => 7,
        _ => 8,
    }
}

struct Bits {
    out: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn send(&mut self, value: u16, length: u8) {
        self.pending |= u64::from(value) << self.count;
        self.count += u32::from(length);
        while self.count >= 8 {
            self.out.push(self.pending as u8);
            self.pending >>= 8;
            self.count -= 8;
        }
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.out.push(self.pending as u8);
        }
        self.pending = 0;
        self.count = 0;
    }
}

pub(crate) struct Trees {
    bits: Bits,
    /// Distance (0 for a literal) and literal or length minus 3.
    symbols: Vec<(u16, u8)>,
    literal_freq: [u32; L_CODES],
    distance_freq: [u32; D_CODES],
    length_base: [usize; 29],
    distance_base: [usize; D_CODES],
    opt_len: usize,
    static_len: usize,
}

impl Trees {
    pub(crate) fn new(out: Vec<u8>) -> Self {
        Self {
            bits: Bits {
                out,
                pending: 0,
                count: 0,
            },
            symbols: Vec::with_capacity(SYMBOLS),
            literal_freq: [0; L_CODES],
            distance_freq: [0; D_CODES],
            length_base: bases(&EXTRA_LENGTH),
            distance_base: bases(&EXTRA_DISTANCE),
            opt_len: 0,
            static_len: 0,
        }
    }

    pub(crate) fn into_output(mut self) -> Vec<u8> {
        self.bits.align();
        self.bits.out
    }

    fn length_code(&self, length: usize) -> usize {
        // The longest match has a code of its own.
        if length == MAX_MATCH {
            return 28;
        }
        self.length_base[..28].partition_point(|&base| base <= length - MIN_MATCH) - 1
    }

    fn distance_code(&self, distance: usize) -> usize {
        self.distance_base.partition_point(|&base| base < distance) - 1
    }

    /// Returns true when the block is full.
    pub(crate) fn tally_literal(&mut self, byte: u8) -> bool {
        self.symbols.push((0, byte));
        self.literal_freq[usize::from(byte)] += 1;
        self.symbols.len() == SYMBOLS
    }

    pub(crate) fn tally_match(&mut self, distance: usize, length: usize) -> bool {
        self.symbols
            .push((distance as u16, (length - MIN_MATCH) as u8));
        let length_code = self.length_code(length);
        self.literal_freq[length_code + LITERALS + 1] += 1;
        let distance_code = self.distance_code(distance);
        self.distance_freq[distance_code] += 1;
        self.symbols.len() == SYMBOLS
    }

    fn build(
        &mut self,
        freq: &[u32],
        static_lengths: StaticLengths,
        extra: &[u8],
        extra_base: usize,
        max_length: usize,
    ) -> Tree {
        let elems = freq.len();
        let mut f = [0u32; HEAP_SIZE];
        f[..elems].copy_from_slice(freq);
        let mut depth = [0u8; HEAP_SIZE];
        let mut dad = [0usize; HEAP_SIZE];
        let mut len = [0u8; HEAP_SIZE];
        let mut heap = [0usize; HEAP_SIZE];
        let mut heap_len = 0;
        let mut heap_max = HEAP_SIZE;
        let mut max_code = None;
        for (n, &count) in freq.iter().enumerate() {
            if count != 0 {
                heap_len += 1;
                heap[heap_len] = n;
                max_code = Some(n);
            }
        }
        // A tree needs two codes, so unused symbols get a frequency of one.
        while heap_len < 2 {
            let node = match max_code {
                None => 0,
                Some(m) if m < 2 => m + 1,
                Some(_) => 0,
            };
            max_code = Some(max_code.map_or(node, |m| m.max(node)));
            heap_len += 1;
            heap[heap_len] = node;
            f[node] = 1;
            self.opt_len = self.opt_len.wrapping_sub(1);
            if let Some(lengths) = static_lengths {
                self.static_len = self.static_len.wrapping_sub(usize::from(lengths(node)));
            }
        }
        let max_code = max_code.unwrap_or(0);

        fn down(
            heap: &mut [usize; HEAP_SIZE],
            heap_len: usize,
            f: &[u32],
            depth: &[u8],
            mut k: usize,
        ) {
            let smaller =
                |n: usize, m: usize| f[n] < f[m] || (f[n] == f[m] && depth[n] <= depth[m]);
            let v = heap[k];
            let mut j = k << 1;
            while j <= heap_len {
                if j < heap_len && smaller(heap[j + 1], heap[j]) {
                    j += 1;
                }
                if smaller(v, heap[j]) {
                    break;
                }
                heap[k] = heap[j];
                k = j;
                j <<= 1;
            }
            heap[k] = v;
        }

        for n in (1..=heap_len / 2).rev() {
            down(&mut heap, heap_len, &f, &depth, n);
        }
        let mut node = elems;
        loop {
            let n = heap[1];
            heap[1] = heap[heap_len];
            heap_len -= 1;
            down(&mut heap, heap_len, &f, &depth, 1);
            let m = heap[1];
            heap_max -= 1;
            heap[heap_max] = n;
            heap_max -= 1;
            heap[heap_max] = m;
            f[node] = f[n] + f[m];
            depth[node] = depth[n].max(depth[m]) + 1;
            dad[n] = node;
            dad[m] = node;
            heap[1] = node;
            node += 1;
            down(&mut heap, heap_len, &f, &depth, 1);
            if heap_len < 2 {
                break;
            }
        }
        heap_max -= 1;
        heap[heap_max] = heap[1];

        // Bit lengths, limited to max_length.
        let mut count = [0u16; MAX_BITS + 1];
        let mut overflow = 0i32;
        len[heap[heap_max]] = 0;
        for &n in &heap[heap_max + 1..] {
            let mut bits = usize::from(len[dad[n]]) + 1;
            if bits > max_length {
                bits = max_length;
                overflow += 1;
            }
            len[n] = bits as u8;
            if n > max_code {
                continue;
            }
            count[bits] += 1;
            let xbits = if n >= extra_base {
                usize::from(extra[n - extra_base])
            } else {
                0
            };
            let weight = f[n] as usize;
            self.opt_len = self.opt_len.wrapping_add(weight * (bits + xbits));
            if let Some(lengths) = static_lengths {
                self.static_len = self
                    .static_len
                    .wrapping_add(weight * (usize::from(lengths(n)) + xbits));
            }
        }
        if overflow != 0 {
            loop {
                let mut bits = max_length - 1;
                while count[bits] == 0 {
                    bits -= 1;
                }
                count[bits] -= 1;
                count[bits + 1] += 2;
                count[max_length] -= 1;
                overflow -= 2;
                if overflow <= 0 {
                    break;
                }
            }
            let mut h = HEAP_SIZE;
            for bits in (1..=max_length).rev() {
                let mut n = count[bits];
                while n != 0 {
                    h -= 1;
                    let m = heap[h];
                    if m > max_code {
                        continue;
                    }
                    if usize::from(len[m]) != bits {
                        let change = (bits as isize - isize::from(len[m])) * f[m] as isize;
                        self.opt_len = self.opt_len.wrapping_add_signed(change);
                        len[m] = bits as u8;
                    }
                    n -= 1;
                }
            }
        }

        let mut codes = vec![Code::default(); elems];
        for (n, code) in codes.iter_mut().enumerate().take(max_code + 1) {
            if f[n] != 0 {
                code.len = len[n];
            }
        }
        generate_codes(&mut codes, &count);
        Tree { codes, max_code }
    }

    pub(crate) fn flush_block(&mut self, stored: Option<&[u8]>, length: usize, last: bool) {
        let literal_freq = {
            let mut freq = self.literal_freq;
            freq[END_BLOCK] += 1;
            freq
        };
        let distance_freq = self.distance_freq;
        let literals = self.build(
            &literal_freq,
            Some(static_literal_len),
            &EXTRA_LENGTH,
            LITERALS + 1,
            MAX_BITS,
        );
        let distances = self.build(&distance_freq, Some(|_| 5), &EXTRA_DISTANCE, 0, MAX_BITS);

        let mut bl_freq = [0u32; BL_CODES];
        for tree in [&literals, &distances] {
            for (symbol, ..) in run_lengths(tree) {
                bl_freq[symbol] += 1;
            }
        }
        // The extra bits of the bit length code count for the dynamic size only.
        let lengths = self.build(&bl_freq, None, &EXTRA_BL, 0, 7);
        let mut max_index = BL_CODES - 1;
        while max_index >= 3 && lengths.codes[BL_ORDER[max_index]].len == 0 {
            max_index -= 1;
        }
        self.opt_len = self.opt_len.wrapping_add(3 * (max_index + 1) + 5 + 5 + 4);

        let static_bytes = (self.static_len.wrapping_add(3 + 7)) >> 3;
        let opt_bytes = ((self.opt_len.wrapping_add(3 + 7)) >> 3).min(static_bytes);
        let final_bit = u16::from(last);

        match stored {
            Some(data) if length + 4 <= opt_bytes => {
                self.bits.send(final_bit, 3);
                self.bits.align();
                let len = length as u16;
                self.bits.out.extend_from_slice(&len.to_le_bytes());
                self.bits.out.extend_from_slice(&(!len).to_le_bytes());
                self.bits.out.extend_from_slice(data);
            }
            _ if static_bytes == opt_bytes => {
                self.bits.send(2 | final_bit, 3);
                let mut literal_codes = [Code::default(); 288];
                let mut count = [0u16; MAX_BITS + 1];
                for (symbol, code) in literal_codes.iter_mut().enumerate() {
                    code.len = static_literal_len(symbol);
                    count[usize::from(code.len)] += 1;
                }
                generate_codes(&mut literal_codes, &count);
                let distance_codes: [Code; D_CODES] = std::array::from_fn(|n| Code {
                    code: (n as u16).reverse_bits() >> 11,
                    len: 5,
                });
                self.send_symbols(&literal_codes, &distance_codes);
            }
            _ => {
                self.bits.send(4 | final_bit, 3);
                self.bits.send((literals.max_code + 1 - 257) as u16, 5);
                self.bits.send(distances.max_code as u16, 5);
                self.bits.send((max_index + 1 - 4) as u16, 4);
                for &index in &BL_ORDER[..=max_index] {
                    self.bits.send(u16::from(lengths.codes[index].len), 3);
                }
                for tree in [&literals, &distances] {
                    for (symbol, extra, extra_bits) in run_lengths(tree) {
                        let code = lengths.codes[symbol];
                        self.bits.send(code.code, code.len);
                        self.bits.send(extra, extra_bits);
                    }
                }
                self.send_symbols(&literals.codes, &distances.codes);
            }
        }

        self.symbols.clear();
        self.literal_freq = [0; L_CODES];
        self.distance_freq = [0; D_CODES];
        self.opt_len = 0;
        self.static_len = 0;
        if last {
            self.bits.align();
        }
    }

    fn send_symbols(&mut self, literals: &[Code], distances: &[Code]) {
        let symbols = std::mem::take(&mut self.symbols);
        for &(distance, value) in &symbols {
            if distance == 0 {
                let code = literals[usize::from(value)];
                self.bits.send(code.code, code.len);
                continue;
            }
            let length = usize::from(value) + MIN_MATCH;
            let index = self.length_code(length);
            let code = literals[index + LITERALS + 1];
            self.bits.send(code.code, code.len);
            if EXTRA_LENGTH[index] != 0 {
                let extra = length - MIN_MATCH - self.length_base[index];
                self.bits.send(extra as u16, EXTRA_LENGTH[index]);
            }
            let distance = usize::from(distance);
            let index = self.distance_code(distance);
            let code = distances[index];
            self.bits.send(code.code, code.len);
            let extra = distance - 1 - self.distance_base[index];
            self.bits.send(extra as u16, EXTRA_DISTANCE[index]);
        }
        let end = literals[END_BLOCK];
        self.bits.send(end.code, end.len);
        self.symbols = symbols;
    }
}

/// The bit lengths of a tree as symbols of the bit length code, each with the
/// value and the width of its extra bits.
fn run_lengths(tree: &Tree) -> Vec<(usize, u16, u8)> {
    let mut out = Vec::new();
    let lengths: Vec<u8> = tree.codes[..=tree.max_code].iter().map(|c| c.len).collect();
    let mut previous = None;
    let mut next = lengths[0];
    let (mut max_count, mut min_count) = if next == 0 { (138, 3) } else { (7, 4) };
    let mut count = 0;
    for n in 0..lengths.len() {
        let current = next;
        next = lengths.get(n + 1).copied().unwrap_or(0xff);
        count += 1;
        if count < max_count && current == next {
            continue;
        } else if count < min_count {
            out.extend(std::iter::repeat_n((usize::from(current), 0, 0), count));
        } else if current != 0 {
            if previous != Some(current) {
                out.push((usize::from(current), 0, 0));
                count -= 1;
            }
            out.push((16, count as u16 - 3, 2));
        } else if count <= 10 {
            out.push((17, count as u16 - 3, 3));
        } else {
            out.push((18, count as u16 - 11, 7));
        }
        count = 0;
        previous = Some(current);
        (max_count, min_count) = if next == 0 {
            (138, 3)
        } else if current == next {
            (6, 3)
        } else {
            (7, 4)
        };
    }
    out
}
