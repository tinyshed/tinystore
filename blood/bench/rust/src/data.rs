//! The made-up data of ../scenes.md, the same in both programs.

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn pick(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// The number of a word. Small numbers are more common.
    pub fn word(&mut self) -> u64 {
        let most = self.pick(20_000) + 1;
        self.pick(most)
    }

    pub fn words(&mut self, count: usize) -> String {
        (0..count).map(|_| format!("w{}", self.word())).collect::<Vec<_>>().join(" ")
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(count + 8);
        while bytes.len() < count {
            bytes.extend_from_slice(&self.next().to_le_bytes());
        }
        bytes.truncate(count);
        bytes
    }
}

pub fn key(number: u64) -> String {
    format!("user-{number:06}")
}
