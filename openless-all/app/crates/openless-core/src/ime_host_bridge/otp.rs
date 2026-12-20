/// Extract the first standalone 4-8 digit ASCII SMS verification code.
pub fn extract_sms_code(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let right_ok = i == bytes.len() || !bytes[i].is_ascii_alphanumeric();
            if (4..=8).contains(&len) && left_ok && right_ok {
                return Some(text[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::extract_sms_code;

    #[test]
    fn extracts_standalone_4_to_8_digit_codes() {
        assert_eq!(
            extract_sms_code("您的验证码是 482910，5分钟内有效"),
            Some("482910".into())
        );
        assert_eq!(extract_sms_code("Code: 1234."), Some("1234".into()));
        assert_eq!(
            extract_sms_code("ID abc123456def 98765432"),
            Some("98765432".into())
        );
        assert_eq!(extract_sms_code("short 123 or long 123456789"), None);
    }
}
