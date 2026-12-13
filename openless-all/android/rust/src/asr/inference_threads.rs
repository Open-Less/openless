pub(crate) fn configured_threads(value: Option<&str>) -> i32 {
    value
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|count| (1..=8).contains(count))
        .unwrap_or(1)
}

#[cfg(test)]
#[test]
fn android_inference_defaults_to_one_thread() {
    assert_eq!(configured_threads(None), 1);
    assert_eq!(configured_threads(Some("3")), 3);
    for invalid in ["0", "9", "invalid"] {
        assert_eq!(configured_threads(Some(invalid)), 1);
    }
}
