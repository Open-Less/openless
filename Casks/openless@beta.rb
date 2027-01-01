cask "openless@beta" do
  arch arm: "aarch64", intel: "x64"

  version "2.0.5-Beta.2"
  sha256 arm:   "114959fa3c62ee65e07d010e1635e641d05530142bb5a2d31f29988eac76eeac",
         intel: "62b117fd294664237a64f5dbb6806d1c57f3f7bc54253419ab9377d09468faa2"

  url "https://github.com/Open-Less/openless/releases/download/v#{version.to_s.split("+", 2).first}-tauri/OpenLess_#{version}_#{arch}.dmg"
  name "OpenLess Beta"
  desc "Menu-bar voice input layer"
  homepage "https://github.com/Open-Less/openless"

  livecheck do
    url "https://api.github.com/repos/Open-Less/openless/releases"
    regex(/^v(\d+\.\d+\.\d+-Beta\.\d+)-tauri$/i)
    strategy :json do |json, regex|
      json.filter_map do |release|
        next if release["draft"] || !release["prerelease"]

        release["tag_name"][regex, 1]
      end
    end
  end

  auto_updates true
  conflicts_with cask: "openless"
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
