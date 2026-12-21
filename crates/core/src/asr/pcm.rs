//! Shared 16 kHz / mono / 16-bit PCM duration calculation.

const PCM_BYTES_PER_SAMPLE: u64 = 2;
const PCM_SAMPLE_RATE_HZ: u64 = 16_000;

pub fn pcm_duration_ms_from_bytes(bytes: u64) -> u64 {
    (bytes / PCM_BYTES_PER_SAMPLE) * 1000 / PCM_SAMPLE_RATE_HZ
}

pub fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    pcm_duration_ms_from_bytes(pcm.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_second_of_16k_i16_pcm_is_1000ms() {
        assert_eq!(pcm_duration_ms(&vec![0u8; 32_000]), 1000);
        assert_eq!(pcm_duration_ms_from_bytes(32_000), 1000);
    }

    #[test]
    fn odd_trailing_byte_is_floored() {
        assert_eq!(pcm_duration_ms(&[0u8; 33]), pcm_duration_ms(&[0u8; 32]));
    }
}
