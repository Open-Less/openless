use anyhow::Result;

pub(super) const REPOSITORY: &str = "https://github.com/k2-fsa/sherpa-onnx";
pub(super) const VERSION: &str = "v1.13.8";

pub(super) struct Asset {
    pub stem: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    // These hashes also verify an existing installation before the first dlopen on each launch.
    pub libraries: &'static [(&'static str, &'static str)],
}
impl Asset {
    pub fn url(&self) -> String {
        format!(
            "{REPOSITORY}/releases/download/{VERSION}/{}.tar.bz2",
            self.stem
        )
    }
}

pub(super) fn current() -> Result<&'static Asset> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok(&Asset {
            stem: "sherpa-onnx-v1.13.8-osx-arm64-shared-no-tts-lib",
            bytes: 8292111,
            sha256: "f3e0cbd86cc3f38dad30c97921b40e9a8bcc6f2c943777eb76ad77176993e417",
            libraries: &[
                (
                    "libsherpa-onnx-c-api.dylib",
                    "ae729669633008692c670d4e4c942db7ea5bdc38abc2f479516062d48849e9d1",
                ),
                (
                    "libonnxruntime.dylib",
                    "3567d114f7299d559993e536d605a6f46d7bc9d2542004accc80ee9bf5457f0b",
                ),
            ],
        }),
        ("macos", "x86_64") => Ok(&Asset {
            stem: "sherpa-onnx-v1.13.8-osx-x64-shared-no-tts-lib",
            bytes: 9538955,
            sha256: "c4d94cce92b6e04df1f17d247c3ac4e61b21359be80e940a0408e039e36a4d7e",
            libraries: &[
                (
                    "libsherpa-onnx-c-api.dylib",
                    "c7209fe5b0b0f4257f74af7d7c3a9af171f0cf5de770543ddd5aef22f26c6d65",
                ),
                (
                    "libonnxruntime.dylib",
                    "2bf27180c09e6fd3f407c9ab25205ebf1ff95f2d53bfa35e35409b5849e0ac70",
                ),
            ],
        }),
        ("windows", "x86_64") => Ok(&Asset {
            stem: "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts-lib",
            bytes: 7536080,
            sha256: "a1253e665c4f236119c443c8932a8acfca32a546c78c05962d483c9a0eae21b7",
            libraries: &[
                (
                    "sherpa-onnx-c-api.dll",
                    "86c7807d12982aa31c5cae57c686f30df9e5d5db4309b314d1efd5c873a8333c",
                ),
                (
                    "onnxruntime.dll",
                    "7f66f939a881baf4f46a2216496798edf4a1429878b646d12674aa62f27d8a25",
                ),
                (
                    "onnxruntime_providers_shared.dll",
                    "551d0e1fe4c227d8542314ba718d52f4379e0c7bfe729a37c59833a884e27b4d",
                ),
            ],
        }),
        ("linux", "x86_64") => Ok(&Asset {
            stem: "sherpa-onnx-v1.13.8-linux-x64-shared-no-tts-lib",
            bytes: 9249201,
            sha256: "bf2d998c8b07012cd5098f3b92673bc1333fd9b927767d7cb664be8190d8bc0b",
            libraries: &[
                (
                    "libsherpa-onnx-c-api.so",
                    "c067b18cd746e49eb5016ee428196d21e1df14c14a3c54f128c1ac95f6aaed50",
                ),
                (
                    "libonnxruntime.so",
                    "4b3607aebd1784b26b6f9b20e4bd974c7ab8287043e4d095cb7d2cb40b5e566e",
                ),
            ],
        }),
        ("linux", "aarch64") => Ok(&Asset {
            stem: "sherpa-onnx-v1.13.8-linux-aarch64-shared-cpu-lib",
            bytes: 12595068,
            sha256: "fb98b80628a383909bf83626daca2e0d0ffc93bf1f7d222eaaa4282b388f072f",
            libraries: &[
                (
                    "libsherpa-onnx-c-api.so",
                    "11378e1aea169aecb59a4d41ca8da6f5ee4f3614c34a4b908dd78de7646a518d",
                ),
                (
                    "libonnxruntime.so",
                    "cfc800d4438f15e8d9017521326776ca7117d8783cb847ccccc2fc61ac4d540f",
                ),
            ],
        }),
        _ => anyhow::bail!("Sherpa runtime is unavailable for this architecture"),
    }
}
