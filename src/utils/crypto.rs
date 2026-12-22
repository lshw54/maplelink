//! DES ECB decryption for Beanfun OTP retrieval.
//!
//! DES ECB decryption matching the original WCDESComp.DecryStrHex:
//! DES ECB mode, no padding, ASCII key, hex-encoded ciphertext input.

use des::cipher::{BlockCipherDecrypt, KeyInit};
use des::Des;

/// Decode a hex string into bytes; `None` on odd length or a non-hex digit.
fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Decrypt a hex-encoded DES ECB ciphertext using an 8-byte ASCII key.
///
/// Returns the decrypted ASCII string with null bytes trimmed.
///
/// # Errors
///
/// Returns `None` if the key is not exactly 8 bytes, the hex string is
/// invalid, or the ciphertext length is not a multiple of 8 bytes.
pub fn des_ecb_decrypt_hex(hex_ciphertext: &str, key_ascii: &str) -> Option<String> {
    if key_ascii.len() != 8 {
        return None;
    }

    let key_bytes: [u8; 8] = key_ascii.as_bytes().try_into().ok()?;
    let cipher = Des::new_from_slice(&key_bytes).ok()?;

    let ciphertext = decode_hex(hex_ciphertext)?;
    if ciphertext.is_empty() || ciphertext.len() % 8 != 0 {
        return None;
    }

    let mut plaintext = ciphertext;
    for chunk in plaintext.as_chunks_mut::<8>().0 {
        let block: &mut des::cipher::Array<u8, _> = chunk.as_mut_slice().try_into().unwrap();
        cipher.decrypt_block(block);
    }

    // Trim null bytes and convert to ASCII string
    let trimmed: Vec<u8> = plaintext.into_iter().take_while(|&b| b != 0).collect();
    String::from_utf8(trimmed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypt_known_value() {
        // Encrypt "HELLO123" with key "TESTKEY1" in DES ECB, no padding
        // We test round-trip by encrypting first
        use des::cipher::BlockCipherEncrypt;

        let key = b"TESTKEY1";
        let plaintext = b"HELLO123"; // exactly 8 bytes
        let cipher = Des::new_from_slice(key).unwrap();

        let mut block = *plaintext;
        let ga: &mut des::cipher::Array<u8, _> = (&mut block[..]).try_into().unwrap();
        cipher.encrypt_block(ga);

        let hex_ct: String = block.iter().map(|b| format!("{b:02X}")).collect();
        let result = des_ecb_decrypt_hex(&hex_ct, "TESTKEY1").unwrap();
        assert_eq!(result, "HELLO123");
    }

    #[test]
    fn invalid_key_length_returns_none() {
        assert!(des_ecb_decrypt_hex("0000000000000000", "SHORT").is_none());
    }

    #[test]
    fn invalid_hex_returns_none() {
        assert!(des_ecb_decrypt_hex("ZZZZ", "TESTKEY1").is_none());
    }

    #[test]
    fn non_multiple_of_8_returns_none() {
        assert!(des_ecb_decrypt_hex("00000000000000", "TESTKEY1").is_none());
    }

    #[test]
    fn trims_null_bytes() {
        use des::cipher::BlockCipherEncrypt;

        let key = b"TESTKEY1";
        // "HI" + 6 null bytes
        let mut plaintext = [0u8; 8];
        plaintext[0] = b'H';
        plaintext[1] = b'I';

        let cipher = Des::new_from_slice(key).unwrap();
        let ga: &mut des::cipher::Array<u8, _> = (&mut plaintext[..]).try_into().unwrap();
        cipher.encrypt_block(ga);

        let hex_ct: String = plaintext.iter().map(|b| format!("{b:02X}")).collect();
        let result = des_ecb_decrypt_hex(&hex_ct, "TESTKEY1").unwrap();
        assert_eq!(result, "HI");
    }
}
