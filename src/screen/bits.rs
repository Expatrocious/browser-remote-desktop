//! Writing the small headers of a video bit by bit.

#[derive(Default)]
pub struct Bits {
    out: Vec<u8>,
    now: u8,
    used: u32,
}

impl Bits {
    pub fn new() -> Bits {
        Bits::default()
    }

    /// The lowest `n` bits of `v`.
    pub fn u(&mut self, n: u32, v: u32) -> &mut Self {
        for i in (0..n).rev() {
            self.now = self.now << 1 | (v >> i & 1) as u8;
            self.used += 1;
            if self.used == 8 {
                self.out.push(self.now);
                self.now = 0;
                self.used = 0;
            }
        }
        self
    }

    pub fn flag(&mut self, v: bool) -> &mut Self {
        self.u(1, v as u32)
    }

    /// A number whose length shows its size (Exp-Golomb).
    pub fn ue(&mut self, v: u32) -> &mut Self {
        let v = v + 1;
        let n = 32 - v.leading_zeros();
        self.u(n - 1, 0).u(n, v)
    }

    pub fn se(&mut self, v: i32) -> &mut Self {
        self.ue(if v > 0 { 2 * v as u32 - 1 } else { (-2 * v) as u32 })
    }

    /// The end mark of a header that stands alone.
    pub fn end(&mut self) -> &mut Self {
        self.u(1, 1);
        while self.used != 0 {
            self.u(1, 0);
        }
        self
    }

    pub fn bits(&self) -> usize {
        self.out.len() * 8 + self.used as usize
    }

    /// As a unit of the video: start mark, the unit's own first bytes, then our bits without anything that looks like
    /// another start mark. Returns the bytes and how many bits of them count.
    pub fn unit(&self, head: &[u8]) -> (Vec<u8>, usize) {
        let mut body = head.to_vec();
        body.extend(&self.out);
        if self.used != 0 {
            body.push(self.now << (8 - self.used));
        }
        let mut out = vec![0, 0, 0, 1];
        let (mut zeros, mut added) = (0, 0);
        for b in body {
            if zeros >= 2 && b <= 3 {
                out.push(3);
                zeros = 0;
                added += 1;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            out.push(b);
        }
        (out, (4 + head.len() + added) * 8 + self.bits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let mut b = Bits::new();
        b.ue(0).ue(1).ue(2).ue(3).se(1).se(-1).se(2);
        // 1 010 011 00100 010 011 00100
        assert_eq!(b.bits(), 1 + 3 + 3 + 5 + 3 + 3 + 5);
        b.end();
        assert_eq!(b.out, [0b1010_0110, 0b0100_0100, 0b1100_1001]);
    }

    #[test]
    fn no_false_start_marks() {
        let mut b = Bits::new();
        b.u(8, 0).u(8, 0).u(8, 1).u(8, 0).u(8, 0).u(8, 0).u(3, 0b101);
        let (bytes, bits) = b.unit(&[0x67]);
        assert_eq!(bytes, [0, 0, 0, 1, 0x67, 0, 0, 3, 1, 0, 0, 3, 0, 0b1010_0000]);
        assert_eq!(bits, 13 * 8 + 3);
    }
}
