use std::{fs, io, path::Path};

const OPT_OUT: &str = ".zipformer-zh-14m-bundle-opt-out";

pub(crate) fn opted_out(data: &Path) -> io::Result<bool> {
    // Outside ModelStore: model deletion and custom-root changes do not erase it.
    data.join(OPT_OUT).try_exists()
}

pub(crate) fn record_opt_out(data: &Path) -> io::Result<()> {
    fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join(OPT_OUT))?
        .sync_all()?;
    fs::File::open(data)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_opt_out_survives_model_deletion_and_repeated_startup() {
        let data = std::env::temp_dir().join(format!("openless-asr-opt-out-{}", std::process::id()));
        fs::create_dir(&data).unwrap();
        let model = data.join("models/custom-root/zipformer");
        fs::create_dir_all(&model).unwrap();
        assert!(!opted_out(&data).unwrap());
        record_opt_out(&data).unwrap();
        fs::remove_dir_all(data.join("models")).unwrap();
        assert!(opted_out(&data).unwrap());
        record_opt_out(&data).unwrap();
        assert!(opted_out(&data).unwrap());
        fs::remove_dir_all(data).unwrap();
    }
}
