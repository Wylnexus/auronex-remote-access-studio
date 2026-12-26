# Homebrew cask for Auronex Remote Access Studio (private tap: Wylnexus/homebrew-tap)
# NOTE: 0.1.0 is an unsigned, UNNOTARIZED candidate. macOS Gatekeeper requires explicit user approval.
cask "auronex-remote-access-studio" do
  version "0.1.0"
  sha256 "REPLACE_WITH_DMG_SHA256_FROM_RELEASE"

  url "https://github.com/Wylnexus/auronex-remote-access-studio/releases/download/v#{version}/Auronex%20Remote%20Access%20Studio_#{version}_universal.dmg"
  name "Auronex Remote Access Studio"
  desc "Cross-platform SSH desktop client"
  homepage "https://github.com/Wylnexus/auronex-remote-access-studio"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Auronex Remote Access Studio.app"

  caveats do
    <<~EOS
      Auronex Remote Access Studio 0.1.0 is an UNSIGNED, UNNOTARIZED candidate.
      On first launch, right-click the app in /Applications and choose "Open"
      (or go to System Settings > Privacy & Security and allow it).
      If macOS reports the app is damaged, verify the SHA-256 first, then run:
        xattr -dr com.apple.quarantine "/Applications/Auronex Remote Access Studio.app"
    EOS
  end
end
