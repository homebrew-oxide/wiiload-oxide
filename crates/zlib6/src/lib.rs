// SPDX-License-Identifier: Zlib
// Copyright (C) 1995-2023 Jean-loup Gailly and Mark Adler
//
// Altered version: a Rust port of the level 6 path of deflate.c and trees.c.

//! A zlib stream that is byte for byte what `compress2(.., 6)` of zlib writes.
//!
//! Other deflate implementations choose other matches and blocks, so their
//! output differs although it decodes to the same data.

mod trees;

use trees::Trees;

const W_SIZE: usize = 1 << 15;
const W_MASK: usize = W_SIZE - 1;
const HASH_MASK: usize = (1 << 15) - 1;
const HASH_SHIFT: usize = 5;
pub(crate) const MIN_MATCH: usize = 3;
pub(crate) const MAX_MATCH: usize = 258;
const MIN_LOOKAHEAD: usize = MAX_MATCH + MIN_MATCH + 1;
const MAX_DIST: usize = W_SIZE - MIN_LOOKAHEAD;
const TOO_FAR: usize = 4096;
// Level 6 of zlib's configuration table.
const GOOD_LENGTH: usize = 8;
const MAX_LAZY: usize = 16;
const NICE_LENGTH: usize = 128;
const MAX_CHAIN: usize = 128;

struct Matcher<'a> {
    input: &'a [u8],
    window: Vec<u8>,
    head: Vec<u16>,
    prev: Vec<u16>,
    hash: usize,
    start: usize,
    lookahead: usize,
    match_start: usize,
    prev_length: usize,
    block_start: isize,
}

impl Matcher<'_> {
    fn update_hash(&mut self, byte: u8) {
        self.hash = ((self.hash << HASH_SHIFT) ^ usize::from(byte)) & HASH_MASK;
    }

    fn insert(&mut self, position: usize) -> usize {
        self.update_hash(self.window[position + MIN_MATCH - 1]);
        let head = self.head[self.hash];
        self.prev[position & W_MASK] = head;
        self.head[self.hash] = position as u16;
        usize::from(head)
    }

    fn fill_window(&mut self) {
        loop {
            let mut more = 2 * W_SIZE - self.lookahead - self.start;
            if self.start >= W_SIZE + MAX_DIST {
                self.window.copy_within(W_SIZE..2 * W_SIZE - more, 0);
                self.match_start = self.match_start.wrapping_sub(W_SIZE);
                self.start -= W_SIZE;
                self.block_start -= W_SIZE as isize;
                for entry in self.head.iter_mut().chain(&mut self.prev) {
                    *entry = entry.saturating_sub(W_SIZE as u16);
                }
                more += W_SIZE;
            }
            if self.input.is_empty() {
                return;
            }
            let count = more.min(self.input.len());
            let (now, later) = self.input.split_at(count);
            let end = self.start + self.lookahead;
            self.window[end..end + count].copy_from_slice(now);
            self.input = later;
            self.lookahead += count;
            if self.lookahead >= MIN_MATCH {
                self.hash = usize::from(self.window[self.start]);
                self.update_hash(self.window[self.start + 1]);
            }
            if self.lookahead >= MIN_LOOKAHEAD || self.input.is_empty() {
                return;
            }
        }
    }

    fn longest_match(&mut self, mut candidate: usize) -> usize {
        let window = &self.window;
        let scan = self.start;
        let mut chain = MAX_CHAIN;
        let mut best = self.prev_length;
        let nice = NICE_LENGTH.min(self.lookahead);
        let limit = scan.saturating_sub(MAX_DIST);
        if self.prev_length >= GOOD_LENGTH {
            chain >>= 2;
        }
        loop {
            if window[candidate + best] == window[scan + best]
                && window[candidate + best - 1] == window[scan + best - 1]
                && window[candidate..candidate + 2] == window[scan..scan + 2]
            {
                // The third byte is equal because the hashes are.
                let length = 3 + window[scan + 3..scan + MAX_MATCH]
                    .iter()
                    .zip(&window[candidate + 3..])
                    .take_while(|(a, b)| a == b)
                    .count();
                if length > best {
                    self.match_start = candidate;
                    best = length;
                    if length >= nice {
                        break;
                    }
                }
            }
            candidate = usize::from(self.prev[candidate & W_MASK]);
            chain -= 1;
            if candidate <= limit || chain == 0 {
                break;
            }
        }
        best.min(self.lookahead)
    }

    fn flush(&mut self, trees: &mut Trees, last: bool) {
        let length = (self.start as isize - self.block_start) as usize;
        let stored = usize::try_from(self.block_start)
            .ok()
            .map(|from| &self.window[from..from + length]);
        trees.flush_block(stored, length, last);
        self.block_start = self.start as isize;
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 is the largest run that cannot overflow before the reduction.
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

/// Compresses `data` into a zlib stream like `compress2` at level 6.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut m = Matcher {
        input: data,
        // The padding lets the match loop read past the last window position.
        window: vec![0; 2 * W_SIZE + MAX_MATCH],
        head: vec![0; HASH_MASK + 1],
        prev: vec![0; W_SIZE],
        hash: 0,
        start: 0,
        lookahead: 0,
        match_start: 0,
        prev_length: MIN_MATCH - 1,
        block_start: 0,
    };
    let mut trees = Trees::new(vec![0x78, 0x9c]);
    let mut length = MIN_MATCH - 1;
    let mut available = false;
    loop {
        if m.lookahead < MIN_LOOKAHEAD {
            m.fill_window();
            if m.lookahead == 0 {
                break;
            }
        }
        let mut head = 0;
        if m.lookahead >= MIN_MATCH {
            head = m.insert(m.start);
        }
        m.prev_length = length;
        let previous_match = m.match_start;
        length = MIN_MATCH - 1;
        if head != 0 && m.prev_length < MAX_LAZY && m.start - head <= MAX_DIST {
            length = m.longest_match(head);
            if length == MIN_MATCH && m.start - m.match_start > TOO_FAR {
                length = MIN_MATCH - 1;
            }
        }
        if m.prev_length >= MIN_MATCH && length <= m.prev_length {
            let max_insert = m.start + m.lookahead - MIN_MATCH;
            let full = trees.tally_match(m.start - 1 - previous_match, m.prev_length);
            m.lookahead -= m.prev_length - 1;
            for _ in 0..m.prev_length - 2 {
                m.start += 1;
                if m.start <= max_insert {
                    m.insert(m.start);
                }
            }
            available = false;
            length = MIN_MATCH - 1;
            m.start += 1;
            if full {
                m.flush(&mut trees, false);
            }
        } else {
            if available && trees.tally_literal(m.window[m.start - 1]) {
                m.flush(&mut trees, false);
            }
            available = true;
            m.start += 1;
            m.lookahead -= 1;
        }
    }
    if available {
        trees.tally_literal(m.window[m.start - 1]);
    }
    m.flush(&mut trees, true);
    let mut out = trees.into_output();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[cfg(test)]
mod tests;
