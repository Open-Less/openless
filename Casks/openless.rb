cask "openless" do
  arch arm: "aarch64", intel: "x64"

  version "2.0.4"
  sha256 arm:   "90589cd0bff3aac420d2e203cc8391755574130cbc485efe97f45502ce6f5c11",
         intel: "693517951b9195f5c78805760f67ef4de59a318646dd916d35ca295887977f85"

  url "https://github.com/Open-Less/openless/releases/download/v#{version.to_s.split("+", 2).first}-tauri/OpenLess_#{version}_#{arch}.dmg"
  name "OpenLess"
  desc "Menu-bar voice input layer"
  homepage "https://github.com/Open-Less/openless"

  livecheck do
    url :url
    regex(/^v?(\d+(?:\.\d+)+)[._-]tauri$/i)
  end

  auto_updates true
  conflicts_with cask: "openless@beta"
  depends_on macos: (version.major.to_i >= 2 ? :sonoma : :monterey)

  app "OpenLess.app"

  zap trash: [
    "~/Library/Application Support/OpenLess",
    "~/Library/Caches/com.openless.app",
    "~/Library/Logs/OpenLess",
    "~/Library/Preferences/com.openless.app.plist",
    "~/Library/WebKit/com.openless.app",
  ]
end
