//! Big-integer modular exponentiation for RSA — `Feedstock/PDF/Spec/bignum.yaml`
//! merged with its Rust overlay. From-scratch (no `num-bigint`) per the
//! rust-track strategy lock.
//!
//! [`modpow`] is Montgomery multiplication (CIOS, u64 limbs) under a fixed
//! 4-bit window; an even modulus — which only a malformed certificate has
//! — takes the slow binary-long-division path, [`modpow_plain`].
//! [`rsa_private_crt`] is RFC 8017 §5.1.2's CRT form of the private
//! operation.
//!
//! **Timing.** The private exponent is a caller's secret, so the window
//! multiplies on every window (zero included), its table entry is chosen
//! by reading every entry under a mask, and Montgomery's final subtraction
//! is always computed and kept under a mask. That is a discipline at the
//! level of this source; the compiled code has not been measured to be
//! constant-time, and the reductions at the edges — the base modulo the
//! modulus, once — are not.

use std::cmp::Ordering;

/// A non-negative big integer (little-endian `u32` limbs, normalised).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Big {
    limbs: Vec<u32>,
}

impl Big {
    fn zero() -> Big {
        Big { limbs: Vec::new() }
    }

    fn one() -> Big {
        Big { limbs: vec![1] }
    }

    /// `self + other`.
    fn add(&self, other: &Big) -> Big {
        let n = self.limbs.len().max(other.limbs.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let a = *self.limbs.get(i).unwrap_or(&0) as u64;
            let b = *other.limbs.get(i).unwrap_or(&0) as u64;
            let s = a + b + carry;
            out.push(s as u32);
            carry = s >> 32;
        }
        out.push(carry as u32);
        Big { limbs: out }.normalize()
    }

    /// The value as `k` little-endian u64 limbs, or `None` when it does
    /// not fit.
    fn to_u64(&self, k: usize) -> Option<Vec<u64>> {
        let mut out = vec![0u64; k];
        for (i, &l) in self.limbs.iter().enumerate() {
            if l != 0 && i / 2 >= k {
                return None;
            }
            if i / 2 < k {
                out[i / 2] |= (l as u64) << (32 * (i % 2));
            }
        }
        Some(out)
    }

    fn from_u64(v: &[u64]) -> Big {
        let limbs = v.iter().flat_map(|&w| [w as u32, (w >> 32) as u32]).collect();
        Big { limbs }.normalize()
    }

    fn normalize(mut self) -> Big {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        self
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    /// Construct from big-endian bytes.
    pub(crate) fn from_be_bytes(bytes: &[u8]) -> Big {
        let mut limbs = Vec::with_capacity(bytes.len() / 4 + 1);
        // Pack 4 bytes per limb, least-significant group first.
        let mut i = bytes.len();
        while i > 0 {
            let start = i.saturating_sub(4);
            let mut limb = 0u32;
            for &b in &bytes[start..i] {
                limb = (limb << 8) | b as u32;
            }
            limbs.push(limb);
            i = start;
        }
        Big { limbs }.normalize()
    }

    /// Serialise as big-endian bytes, left-padded / truncated to `len`.
    pub(crate) fn to_be_bytes(&self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        for (li, &limb) in self.limbs.iter().enumerate() {
            for byte in 0..4 {
                let pos = li * 4 + byte;
                if pos < len {
                    out[len - 1 - pos] = ((limb >> (8 * byte)) & 0xff) as u8;
                }
            }
        }
        out
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    pub(crate) fn cmp(&self, other: &Big) -> Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i].cmp(&other.limbs[i]);
            }
        }
        Ordering::Equal
    }

    /// Shift left by `bits`.
    fn shl(&self, bits: usize) -> Big {
        if self.is_zero() {
            return Big::zero();
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut out = vec![0u32; self.limbs.len() + limb_shift + 1];
        for (i, &limb) in self.limbs.iter().enumerate() {
            let v = (limb as u64) << bit_shift;
            out[i + limb_shift] |= v as u32;
            out[i + limb_shift + 1] |= (v >> 32) as u32;
        }
        Big { limbs: out }.normalize()
    }

    /// `self -= other`, assuming `self >= other`.
    pub(crate) fn sub_assign(&mut self, other: &Big) {
        let mut borrow = 0i64;
        for i in 0..self.limbs.len() {
            let o = if i < other.limbs.len() { other.limbs[i] as i64 } else { 0 };
            let mut diff = self.limbs[i] as i64 - o - borrow;
            if diff < 0 {
                diff += 1 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            self.limbs[i] = diff as u32;
        }
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    /// Schoolbook multiply.
    pub(crate) fn mul(&self, other: &Big) -> Big {
        if self.is_zero() || other.is_zero() {
            return Big::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let cur = out[i + j] as u64 + (a as u64) * (b as u64) + carry;
                out[i + j] = cur as u32;
                carry = cur >> 32;
            }
            out[i + other.limbs.len()] += carry as u32;
        }
        Big { limbs: out }.normalize()
    }

    /// `self mod modulus` via binary long division.
    pub(crate) fn rem(&self, modulus: &Big) -> Big {
        if self.cmp(modulus) == Ordering::Less {
            return self.clone();
        }
        let mut r = self.clone();
        let mbits = modulus.bit_len();
        loop {
            let rbits = r.bit_len();
            if rbits < mbits {
                break;
            }
            let mut shift = rbits - mbits;
            let mut shifted = modulus.shl(shift);
            if shifted.cmp(&r) == Ordering::Greater {
                if shift == 0 {
                    break;
                }
                shift -= 1;
                shifted = modulus.shl(shift);
            }
            r.sub_assign(&shifted);
        }
        r
    }
}

/// A Montgomery context for an ODD modulus `n` of `k` u64 limbs:
/// `R = 2^(64k)`, `n0 = -n⁻¹ mod 2^64`, `rr = R² mod n`.
struct Mont {
    n: Vec<u64>,
    n0: u64,
    rr: Vec<u64>,
}

impl Mont {
    /// `None` for an even modulus (trap 2) or one below 3.
    fn new(modulus: &Big) -> Option<Mont> {
        if modulus.limbs.first().is_none_or(|l| l & 1 == 0) || modulus.bit_len() < 2 {
            return None;
        }
        let k = modulus.limbs.len().div_ceil(2);
        let n = modulus.to_u64(k)?;
        // Newton's iteration doubles the correct low bits: 1 → 64 in six.
        let mut inv = 1u64;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(inv)));
        }
        // The one division per modulus.
        let rr = Big::one().shl(128 * k).rem(modulus).to_u64(k)?;
        Some(Mont { n, n0: inv.wrapping_neg(), rr })
    }

    fn k(&self) -> usize {
        self.n.len()
    }

    /// `a·b·R⁻¹ mod n`, for `a·b < R·n` (trap 6): CIOS (HAC 14.36), then
    /// the final subtraction computed always and kept under a mask.
    fn mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let (n, k) = (&self.n, self.k());
        let mut t = vec![0u64; k + 2];
        for &bi in b.iter().take(k) {
            let mut c = 0u64;
            for j in 0..k {
                let s = t[j] as u128 + (a[j] as u128) * (bi as u128) + c as u128;
                t[j] = s as u64;
                c = (s >> 64) as u64;
            }
            let s = t[k] as u128 + c as u128;
            t[k] = s as u64;
            t[k + 1] = (s >> 64) as u64;

            let m = t[0].wrapping_mul(self.n0);
            let s = t[0] as u128 + (m as u128) * (n[0] as u128);
            let mut c = (s >> 64) as u64;
            for j in 1..k {
                let s = t[j] as u128 + (m as u128) * (n[j] as u128) + c as u128;
                t[j - 1] = s as u64;
                c = (s >> 64) as u64;
            }
            let s = t[k] as u128 + c as u128;
            t[k - 1] = s as u64;
            t[k] = t[k + 1] + (s >> 64) as u64;
        }
        // t < 2n, so t[k] is 0 or 1. u = t - n; keep t when that borrows.
        let mut u = vec![0u64; k];
        let mut borrow = 0u64;
        for j in 0..k {
            let (d1, b1) = t[j].overflowing_sub(n[j]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            u[j] = d2;
            borrow = (b1 | b2) as u64;
        }
        let keep_t = 0u64.wrapping_sub(borrow & (t[k] ^ 1));
        (0..k).map(|j| (t[j] & keep_t) | (u[j] & !keep_t)).collect()
    }

    /// `x mod n` for any `x` that fits `k` limbs: into Montgomery form and
    /// back, no division.
    fn reduce(&self, x: &[u64]) -> Vec<u64> {
        let mut one = vec![0u64; self.k()];
        one[0] = 1;
        self.mul(&self.mul(x, &self.rr), &one)
    }

    /// `base^exp mod n`, `base` already below n, over a fixed 4-bit window
    /// that multiplies on every window (trap 5).
    fn pow(&self, base: &[u64], exp_be: &[u8]) -> Vec<u64> {
        let k = self.k();
        let mut one = vec![0u64; k];
        one[0] = 1;
        let r1 = self.mul(&one, &self.rr); // R mod n: 1 in Montgomery form
        let bm = self.mul(base, &self.rr);
        let mut table = Vec::with_capacity(16);
        table.push(r1.clone());
        for i in 1..16 {
            let next = self.mul(&table[i - 1], &bm);
            table.push(next);
        }
        let mut acc = r1;
        let mut entry = vec![0u64; k];
        for &byte in exp_be {
            for nibble in [byte >> 4, byte & 0x0f] {
                for _ in 0..4 {
                    acc = self.mul(&acc, &acc);
                }
                // Read every entry; keep the one this window names.
                entry.iter_mut().for_each(|w| *w = 0);
                for (i, t) in table.iter().enumerate() {
                    let mask = 0u64.wrapping_sub(((i as u8 ^ nibble) == 0) as u64);
                    for (e, w) in entry.iter_mut().zip(t) {
                        *e |= w & mask;
                    }
                }
                acc = self.mul(&acc, &entry);
            }
        }
        self.mul(&acc, &one)
    }
}

/// `base^exp mod modulus`, `exp_be` big-endian. Modulus 0 and 1 give 0.
pub(crate) fn modpow(base: &Big, exp_be: &[u8], modulus: &Big) -> Big {
    if modulus.bit_len() < 2 {
        return Big::zero();
    }
    let Some(m) = Mont::new(modulus) else {
        return modpow_plain(base, exp_be, modulus);
    };
    let b = base.rem(modulus).to_u64(m.k()).expect("below the modulus, so it fits");
    Big::from_u64(&m.pow(&b, exp_be))
}

/// Square-and-multiply with every product reduced by binary long
/// division — correct for any modulus above 1, and slow (trap 1). The
/// path for an even modulus, and the reference the fast one is checked
/// against.
pub(crate) fn modpow_plain(base: &Big, exp_be: &[u8], modulus: &Big) -> Big {
    if modulus.bit_len() < 2 {
        return Big::zero();
    }
    let mut result = Big::one();
    let base = base.rem(modulus);
    for &byte in exp_be {
        for bit in (0..8).rev() {
            result = result.mul(&result).rem(modulus);
            if (byte >> bit) & 1 == 1 {
                result = result.mul(&base).rem(modulus);
            }
        }
    }
    result.rem(modulus)
}

/// RFC 8017 §5.1.2 RSADP by the CRT: `m1 = c^dP mod p`, `m2 = c^dQ mod q`,
/// `h = (m1 − m2)·qInv mod p`, `m = m2 + q·h`. `None` when a factor is
/// even or below 3, or `qInv` does not fit p's limbs — the caller then
/// uses `d`. The result is unchecked here; the signer checks it (trap 4).
pub(crate) fn rsa_private_crt(c: &Big, p: &[u8], q: &[u8], dp: &[u8], dq: &[u8], qinv: &[u8]) -> Option<Big> {
    let (p, q) = (Big::from_be_bytes(p), Big::from_be_bytes(q));
    let (mp, mq) = (Mont::new(&p)?, Mont::new(&q)?);
    let k = mp.k();
    let m1 = mp.pow(&c.rem(&p).to_u64(k)?, dp);
    let m2 = mq.pow(&c.rem(&q).to_u64(mq.k())?, dq);
    // Trap 3: m2 is below q, not p. Reduce it modulo p by Montgomery when
    // it fits p's limbs (trap 6), by division only when it does not.
    let m2_big = Big::from_u64(&m2);
    let m2p = match m2_big.to_u64(k) {
        Some(x) => mp.reduce(&x),
        None => m2_big.rem(&p).to_u64(k)?,
    };
    // m1 − m2p, adding p back under a mask when it borrows.
    let mut diff = vec![0u64; k];
    let mut borrow = 0u64;
    for j in 0..k {
        let (d1, b1) = m1[j].overflowing_sub(m2p[j]);
        let (d2, b2) = d1.overflowing_sub(borrow);
        diff[j] = d2;
        borrow = (b1 | b2) as u64;
    }
    let add_p = 0u64.wrapping_sub(borrow);
    let mut carry = 0u64;
    for (d, &pj) in diff.iter_mut().zip(&mp.n) {
        let s = *d as u128 + (pj & add_p) as u128 + carry as u128;
        *d = s as u64;
        carry = (s >> 64) as u64;
    }
    // h = diff·qInv mod p: (diff·qInv·R⁻¹)·R²·R⁻¹.
    let qinv = Big::from_be_bytes(qinv).to_u64(k)?;
    let h = mp.mul(&mp.mul(&diff, &qinv), &mp.rr);
    Some(m2_big.add(&q.mul(&Big::from_u64(&h))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_bytes() {
        let b = Big::from_be_bytes(&[0x01, 0x23, 0x45, 0x67, 0x89]);
        assert_eq!(b.to_be_bytes(5), vec![0x01, 0x23, 0x45, 0x67, 0x89]);
    }

    #[test]
    fn small_modpow() {
        // 4^13 mod 497 = 445 (classic RSA worked example).
        // 497 = 0x01F1, 445 = 0x01BD.
        let base = Big::from_be_bytes(&[4]);
        let modn = Big::from_be_bytes(&[0x01, 0xF1]);
        let r = modpow(&base, &[13], &modn);
        assert_eq!(r.to_be_bytes(2), vec![0x01, 0xBD]);
    }

    #[test]
    fn modpow_identity() {
        // 7^1 mod 100 = 7.
        let r = modpow(&Big::from_be_bytes(&[7]), &[1], &Big::from_be_bytes(&[100]));
        assert_eq!(r.to_be_bytes(1), vec![7]);
    }

    fn big(v: u64) -> Big {
        Big::from_be_bytes(&v.to_be_bytes())
    }

    /// Anchor assertion `small_known_powers`.
    #[test]
    fn small_known_powers() {
        assert_eq!(modpow(&big(4), &[13], &big(497)), big(445));
        assert_eq!(modpow(&big(3), &[], &big(7)), big(1), "an empty exponent");
        assert_eq!(modpow(&big(3), &[0], &big(7)), big(1));
        assert_eq!(modpow(&big(123), &[5], &big(1)), Big::zero(), "modulus 1");
        assert_eq!(modpow(&big(123), &[5], &Big::zero()), Big::zero(), "modulus 0 — and no hang");
        assert_eq!(modpow_plain(&big(123), &[5], &Big::zero()), Big::zero());
        // A base above the modulus is reduced first: 1000 ≡ 6 (mod 497).
        assert_eq!(modpow(&big(1000), &[3], &big(497)), big(216));
        // An even modulus takes the plain path and is still right.
        assert_eq!(modpow(&big(3), &[4], &big(10)), big(1));
    }

    /// xorshift64* — deterministic operands for the reference comparison.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.next() as u8).collect()
        }
    }

    /// Anchor assertion `agrees_with_the_reference_square_and_multiply`.
    #[test]
    fn agrees_with_the_reference_square_and_multiply() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut odd = 0;
        for round in 0..300 {
            let mlen = 1 + round % 70;
            let mut m = rng.bytes(mlen);
            m[0] |= 0x80;
            if round % 3 == 0 {
                // Even moduli, a third of the time (trap 2).
                *m.last_mut().unwrap() &= !1;
            } else {
                *m.last_mut().unwrap() |= 1;
                odd += 1;
            }
            if round % 7 == 0 {
                // All ones: the final subtraction is taken most often.
                m.iter_mut().for_each(|b| *b = 0xff);
            }
            let modulus = Big::from_be_bytes(&m);
            let blen = 1 + (rng.next() as usize) % (mlen + 8);
            let base = Big::from_be_bytes(&rng.bytes(blen));
            let elen = (rng.next() as usize) % 24;
            let exp = rng.bytes(elen);
            assert_eq!(
                modpow(&base, &exp, &modulus),
                modpow_plain(&base, &exp, &modulus),
                "round {round}: modulus {m:02x?}"
            );
        }
        assert!(odd > 150);
        // n − 1 squared: the largest values the reduction meets.
        let n = Big::from_be_bytes(&[0xff; 64]);
        let mut nm1 = n.clone();
        nm1.sub_assign(&Big::one());
        assert_eq!(modpow(&nm1, &[2], &n), Big::one());
    }
}
