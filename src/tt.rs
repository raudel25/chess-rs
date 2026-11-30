//! Transposition table: a fixed-size array of positions already searched.
//!
//! Each bucket holds two entries: the first keeps the deepest search (it is only replaced by
//! a deeper one, or when it comes from an earlier search), the second always takes the newest.
//! An entry is packed into two `u64` (the full hash and the data), so the table starts as
//! zeroed memory that the system hands out lazily, and it never needs clearing: each search
//! has a new generation, and old entries are the first to be replaced.

use shakmaty::{Chess, Move, Position};

/// Buckets in the table (a power of two): 1 Mi buckets × 2 entries × 16 bytes = 32 MiB.
const BUCKETS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Exact,
    /// The score is at least this (the search failed high).
    Lower,
    /// The score is at most this (the search failed low).
    Upper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtEntry {
    pub depth: i32,
    pub score: i32,
    pub bound: Bound,
    /// Best move, encoded with [`encode_move`] (0 if there is none).
    pub best: u16,
}

/// A move as 16 bits: origin, destination and promotion. It is never 0, because a move
/// always changes square.
pub fn encode_move(m: &Move) -> u16 {
    let from = m.from().map_or(0, |sq| sq as u16);
    let promotion = m.promotion().map_or(0, |role| role as u16);
    from | (m.to() as u16) << 6 | promotion << 12
}

/// The legal move of `pos` with this code, if any (a hash collision could store a move
/// from another position).
pub fn decode_move(pos: &Chess, code: u16) -> Option<Move> {
    if code == 0 {
        return None;
    }
    pos.legal_moves().into_iter().find(|m| encode_move(m) == code)
}

// Layout of the data word: move (16 bits) | score (32) | depth (8) | bound (2) | generation (6).
const BOUND_SHIFT: u32 = 56;
const GENERATION_SHIFT: u32 = 58;
const GENERATIONS: u8 = 64;

fn pack(entry: &TtEntry, generation: u8) -> u64 {
    let bound = match entry.bound {
        Bound::Exact => 1u64,
        Bound::Lower => 2,
        Bound::Upper => 3,
    };
    let depth = entry.depth.clamp(0, i8::MAX as i32) as u64;
    u64::from(entry.best)
        | u64::from(entry.score as u32) << 16
        | depth << 48
        | bound << BOUND_SHIFT
        | u64::from(generation) << GENERATION_SHIFT
}

fn unpack(data: u64) -> Option<TtEntry> {
    let bound = match (data >> BOUND_SHIFT) & 3 {
        1 => Bound::Exact,
        2 => Bound::Lower,
        3 => Bound::Upper,
        // an empty slot
        _ => return None,
    };
    Some(TtEntry { depth: ((data >> 48) & 0xff) as i32, score: (data >> 16) as u32 as i32, bound, best: data as u16 })
}

fn generation_of(data: u64) -> u8 {
    (data >> GENERATION_SHIFT) as u8
}

/// Slot: [hash, data].
type Bucket = [[u64; 2]; 2];

pub struct TranspositionTable {
    buckets: Vec<Bucket>,
    generation: u8,
}

impl Default for TranspositionTable {
    fn default() -> Self {
        Self::new()
    }
}

impl TranspositionTable {
    pub fn new() -> TranspositionTable {
        // all zeros: allocated as zeroed memory, so it costs nothing until it is used
        TranspositionTable { buckets: vec![[[0; 2]; 2]; BUCKETS], generation: 0 }
    }

    /// Starts a new search: the entries of earlier ones become replaceable.
    pub fn new_search(&mut self) {
        self.generation = (self.generation + 1) % GENERATIONS;
    }

    fn bucket(&self, hash: u64) -> usize {
        hash as usize & (BUCKETS - 1)
    }

    pub fn probe(&self, hash: u64) -> Option<TtEntry> {
        self.buckets[self.bucket(hash)].iter().find(|slot| slot[0] == hash).and_then(|slot| unpack(slot[1]))
    }

    pub fn store(&mut self, hash: u64, mut entry: TtEntry) {
        let generation = self.generation;
        let index = self.bucket(hash);
        let bucket = &mut self.buckets[index];
        if let Some(slot) = bucket.iter_mut().find(|slot| slot[0] == hash) {
            // the same position: keep the best move found before if this search has none
            if entry.best == 0 {
                entry.best = unpack(slot[1]).map_or(0, |old| old.best);
            }
            slot[1] = pack(&entry, generation);
            return;
        }
        let deepest = unpack(bucket[0][1]);
        let replace_deepest = match deepest {
            None => true,
            Some(old) => generation_of(bucket[0][1]) != generation || entry.depth >= old.depth,
        };
        if replace_deepest {
            // the previous deepest entry still has value: it moves to the other slot
            bucket[1] = bucket[0];
            bucket[0] = [hash, pack(&entry, generation)];
        } else {
            bucket[1] = [hash, pack(&entry, generation)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_survive_packing() {
        let mut tt = TranspositionTable::new();
        let pos = Chess::default();
        let m = pos.legal_moves()[5];
        let entry = TtEntry { depth: 9, score: -99_950, bound: Bound::Upper, best: encode_move(&m) };
        tt.store(0xdead_beef, entry);
        assert_eq!(tt.probe(0xdead_beef), Some(entry));
        assert_eq!(decode_move(&pos, entry.best), Some(m));
        assert_eq!(tt.probe(0xbeef), None);
    }

    #[test]
    fn every_legal_move_has_its_own_code() {
        // promotions, castling and en passant included
        let fen = "r3k2r/1P6/8/3pP3/8/8/8/R3K2R w KQkq d6 0 1";
        let pos: Chess = shakmaty::fen::Fen::from_ascii(fen.as_bytes())
            .unwrap()
            .into_position(shakmaty::CastlingMode::Standard)
            .unwrap();
        let codes: Vec<u16> = pos.legal_moves().iter().map(encode_move).collect();
        assert!(codes.iter().all(|&c| c != 0));
        for (i, c) in codes.iter().enumerate() {
            assert!(!codes[i + 1..].contains(c));
        }
        for m in pos.legal_moves() {
            assert_eq!(decode_move(&pos, encode_move(&m)), Some(m));
        }
    }

    #[test]
    fn the_deeper_entry_is_kept() {
        let mut tt = TranspositionTable::new();
        let entry = |depth| TtEntry { depth, score: 0, bound: Bound::Exact, best: 0 };
        // three positions in the same bucket
        let (a, b, c) = (1u64 << 40 | 7, 2u64 << 40 | 7, 3u64 << 40 | 7);
        tt.store(a, entry(10));
        tt.store(b, entry(2));
        tt.store(c, entry(3));
        // the deep one stays; the newest replaced the other shallow one
        assert_eq!(tt.probe(a).map(|e| e.depth), Some(10));
        assert_eq!(tt.probe(b), None);
        assert_eq!(tt.probe(c).map(|e| e.depth), Some(3));
        // in a later search the old deep entry can be replaced
        tt.new_search();
        tt.store(b, entry(1));
        assert_eq!(tt.probe(b).map(|e| e.depth), Some(1));
    }
}
