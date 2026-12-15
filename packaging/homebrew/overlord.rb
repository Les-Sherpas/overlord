# The template of Les-Sherpas/homebrew-tap's Casks/overlord.rb. On every release, release.yml's tap job
# copies it to the tap and packaging/homebrew/update-cask.sh fills in its version and sha256 lines. Edit the cask
# here, never in the tap: the next release overwrites the tap's copy.
require_relative "../lib/github_release_asset"

cask "overlord" do
  version "0.0.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/Les-Sherpas/homebrew-tap/releases/download/overlord-v#{version}/Overlord-#{version}.zip",
      using: GitHubReleaseAssetDownloadStrategy
  name "Overlord"
  desc "Installs the Overlord agent orchestrator and opens its web app"
  homepage "https://github.com/Les-Sherpas/overlord"

  # Les-Sherpas/overlord's homebrew-tap workflow bumps this cask on every release.
  livecheck do
    skip "Updated by the release workflow"
  end

  depends_on arch: :arm64
  # No `depends_on formula:`: Homebrew installs an unpinned formula. On first launch the app's installer installs the gh
  # it downloads overlord's runtime with, and `overlord doctor --host --fix` every other tool but omp, each at the exact
  # version of packaging/pins.lock; omp is the user's own (`omp update` upgrades it).
  depends_on macos: :ventura

  app "Overlord.app"

  # The app is Developer ID signed (release.yml fails otherwise) but not yet notarised: with the quarantine attribute
  # Homebrew puts on every cask download, Gatekeeper refuses to open it. Drop this once releases are notarised.
  # Then the runtime follows the app: the LaunchAgents run ~/.local/share/overlord/current, which no app replaces, so
  # the app's `upgrade` queues this version for the upgrade job (it downloads it, restarts overlord on it, rolls back
  # unless overlordd answers as it). It queues nothing before the first open, which installs the runtime, nor for a
  # runtime at this version or past it. A failed hand-off only warns: the app stays installed, and
  # `overlord upgrade --ref <version>` hands it off by hand.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/Overlord.app"]
    run "{{appdir}}/Overlord.app/Contents/Resources/upgrade",
        args:           ["{{version}}"],
        must_succeed:   false,
        print_stdout:   true,
        writable_paths: ["~/.local/share/overlord", "~/.local/state/overlord/upgrade"]
  end

  # Only the app is quit: Homebrew runs these directives on `brew upgrade` too, and stopping the LaunchAgents there
  # would leave Overlord down until the app is reopened. The postflight's upgrade job restarts them on the new
  # runtime. The caveats say how to stop them before `brew uninstall`.
  uninstall quit: "io.spare-cycles.overlord.app"

  zap launchctl: [
        "io.spare-cycles.overlord.core",
        "io.spare-cycles.overlord.upgrade",
      ],
      # Moved to the Trash, not deleted: the state holds Overlord's database, logs and documents.
      trash:     [
        "~/.local/bin/overlord",
        "~/.local/share/overlord",
        "~/.local/state/overlord",
      ]

  caveats <<~EOS
    Overlord downloads its runtime from Les-Sherpas/overlord, a private repository.
    Before you open Overlord, sign gh in with a GitHub account that can read it:
      gh auth login

    Opening Overlord installs its background services, then opens its web app.

    To stop the background services before you uninstall, run:
      /Applications/Overlord.app/Contents/Resources/uninstall
    `brew uninstall --cask overlord` removes only the app; your data in ~/.local/state/overlord stays.
  EOS
end
