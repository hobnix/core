//! SHA-1 (RFC 3174), for the `Sec-WebSocket-Accept` of the handshake and for nothing else: the digest only proves that the server read
//! the handshake, it protects nothing. Written out here because no crate of this workspace has it and a dependency is not worth 40 lines.

/// The digest of `data`.
pub(super) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while !(message.len() + 8).is_multiple_of(64) {
        message.push(0);
    }
    let bits = u64::try_from(data.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(8);
    message.extend_from_slice(&bits.to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut schedule: Vec<u32> = block
            .chunks_exact(4)
            .filter_map(|word| <[u8; 4]>::try_from(word).ok())
            .map(u32::from_be_bytes)
            .collect();
        for round in 16..80 {
            let back =
                |distance: usize| schedule.get(round - distance).copied().unwrap_or_default();
            let next = (back(3) ^ back(8) ^ back(14) ^ back(16)).rotate_left(1);
            schedule.push(next);
        }
        let [mut first, mut second, mut third, mut fourth, mut fifth] = state;
        for (round, word) in schedule.iter().enumerate() {
            let (mix, constant) = match round / 20 {
                0 => ((second & third) | (!second & fourth), 0x5A82_7999_u32),
                1 => (second ^ third ^ fourth, 0x6ED9_EBA1),
                2 => (
                    (second & third) | (second & fourth) | (third & fourth),
                    0x8F1B_BCDC,
                ),
                _ => (second ^ third ^ fourth, 0xCA62_C1D6),
            };
            let next = first
                .rotate_left(5)
                .wrapping_add(mix)
                .wrapping_add(fifth)
                .wrapping_add(constant)
                .wrapping_add(*word);
            fifth = fourth;
            fourth = third;
            third = second.rotate_left(30);
            second = first;
            first = next;
        }
        for (slot, added) in state.iter_mut().zip([first, second, third, fourth, fifth]) {
            *slot = slot.wrapping_add(added);
        }
    }
    let mut digest = [0_u8; 20];
    for (bytes, word) in digest.chunks_exact_mut(4).zip(state) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(digest: [u8; 20]) -> String {
        hobnix_core::auth::hex(&digest)
    }

    #[test]
    fn the_digests_of_rfc_3174() {
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(sha1(&million)),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }
}
