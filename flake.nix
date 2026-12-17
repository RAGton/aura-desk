{
  description = "AuraDesk — desktop productivity (Linux + Windows), Hermes Agent integration. Linux-only dev shell; Windows builds via CI and local Tauri CLI.";

  inputs = {
    # Track nixos-unstable: matches rolling-release distros (Omarchy etc.).
    # Pin to a specific commit via flake.lock; roll forward deliberately.
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    # rust-overlay provides version-pinned Rust toolchains.
    # Tauri 2.12.4 (stable 2026-10-14) raises MSRV to 1.90. We pin
    # exactly 1.90.0 — Tauri MSRV, not bleeding edge, not pre-Tauri-2.12.
    rust-overlay.url = "github:oxalica/rust-overlay";

    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, rust-overlay, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };

        rust = pkgs.rust-bin.stable."1.90.0".default.override {
          extensions = [ "rust-src" "rust-analyzer" "clippy" "rustfmt" ];
        };

        # The Tauri 2.12 build needs pkg-config to find headers for
        # WebKitGTK 4.1, GTK3, libsoup-3.0, libayatana-appindicator3,
        # librsvg2, and OpenSSL. All of them expose a `.dev` output
        # with lib/pkgconfig/*.pc files. The Nix attribute name is
        # `webkitgtk_4_1` (not `webkit2gtk_4_1`); verified via
        # `nix-instantiate --eval` against nixos-unstable.
        pkgConfigPath = pkgs.lib.makeSearchPath "lib/pkgconfig" [
          pkgs.openssl.dev
          pkgs.webkitgtk_4_1.dev
          pkgs.gtk3.dev
          pkgs.libsoup_3.dev
          pkgs.libayatana-appindicator.dev
          pkgs.librsvg.dev
        ];

        # The Tauri CLI binary. nixpkgs attribute is `cargo-tauri`
        # (NOT `tauri-cli`, which is the GUI companion). Version
        # 2.12.x matches our Tauri runtime.
        cargoTauri = pkgs.cargo-tauri;

        # Explicit bin/ path list for shellHook. Reason: rust-overlay
        # replaces pkgs.rust, and that overlay interaction can prevent
        # `with pkgs; [...]` buildInputs from auto-propagating to PATH
        # on the host. We prepend these paths explicitly so the user
        # gets Nix rust/node/pnpm/cargo-tauri before any system rustup
        # or Hermes-injected PATH entries.
        toolchainBin = pkgs.lib.makeBinPath [
          rust
          pkgs.nodejs_22
          pkgs.pnpm
          cargoTauri
          pkgs.pkg-config
          pkgs.openssl
        ];

        # Runtime library path for dlopen()-based dependencies in devShell
        # (e.g., `libappindicator-sys` loading `libayatana-appindicator3.so.1`
        # during `cargo tauri dev` / `cargo run`).
        devRuntimeLibPath = pkgs.lib.makeLibraryPath [
          pkgs.libayatana-appindicator
          pkgs.gtk3
          pkgs.gdk-pixbuf
          pkgs.glib
          pkgs.webkitgtk_4_1
          pkgs.libsoup_3
          pkgs.librsvg
          pkgs.openssl
          pkgs.atk
          pkgs.cairo
          pkgs.pango
          pkgs.wayland
          pkgs.libpulseaudio
          pkgs.pipewire
        ];

        # Use the pinned overlay toolchain for both Rust packages. The
        # default nixpkgs rustPlatform is otherwise independent of the
        # rust-overlay selection above.
        rustPlatform = pkgs.makeRustPlatform {
          rustc = rust;
          cargo = rust;
        };

        src = ./.;
        version = "0.2.4";
        pnpm = pkgs.pnpm;

        pnpmDeps = pkgs.fetchPnpmDeps {
          pname = "auradesk";
          inherit version src pnpm;
          fetcherVersion = 4;
          hash = "sha256-tGON20kaUiFAAhLSCeRi98R5ga5+pC1MTQTUAXzicnY=";
        };

        auradeskMcp = rustPlatform.buildRustPackage {
          pname = "auradesk-mcp";
          inherit version src;
          cargoRoot = ".";
          cargoHash = "sha256-8RuExL+WUK+283HTriTl/R6Se+Pa3QD8RO/rr2qlalA=";
          cargoBuildFlags = [ "--package" "auradesk-mcp" ];
          cargoInstallFlags = [ "--path" "crates/auradesk-mcp" ];
          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = [ pkgs.sqlite.dev ];
          doCheck = false;

          meta = {
            description = "AuraDesk Model Context Protocol server";
            homepage = "https://github.com/RAGton/aura-desk";
            license = pkgs.lib.licenses.mit;
            mainProgram = "auradesk-mcp";
            platforms = pkgs.lib.platforms.linux;
          };
        };

        auradesk = rustPlatform.buildRustPackage {
          pname = "auradesk";
          inherit version src;
          cargoRoot = ".";
          buildAndTestSubdir = "crates/auradesk";
          cargoHash = "sha256-8RuExL+WUK+283HTriTl/R6Se+Pa3QD8RO/rr2qlalA=";

          pnpmDeps = pnpmDeps;
          pnpmWorkspaces = [ "@auradesk/web" ];

          # libappindicator-sys dlopens this library by soname at runtime;
          # point it at the immutable Nix store path instead of the host filesystem.
          postPatch = ''
            substituteInPlace $cargoDepsCopy/*/libappindicator-sys-*/src/lib.rs --replace-fail "libayatana-appindicator3.so.1" "${pkgs.libayatana-appindicator}/lib/libayatana-appindicator3.so.1"
          '';

          nativeBuildInputs = [
            pkgs.cargo-tauri.hook
            pkgs.nodejs_22
            pkgs.pnpmConfigHook
            pnpm
            pkgs.pkg-config
            pkgs.wrapGAppsHook4
          ];

          buildInputs = [
            pkgs.openssl
            pkgs.aws-lc.dev
            pkgs.webkitgtk_4_1
            pkgs.gtk3
            pkgs.glib
            pkgs.cairo
            pkgs.pango
            pkgs.gdk-pixbuf
            pkgs.atk
            pkgs.libsoup_3
            pkgs.libayatana-appindicator
            pkgs.librsvg
            pkgs.gst_all_1.gstreamer
            pkgs.gst_all_1.gst-plugins-base
            pkgs.gst_all_1.gst-plugins-good
            pkgs.gst_all_1.gst-plugins-bad
            pkgs.pipewire
          ];

          doCheck = false;

          # Podman is a runtime prerequisite: the voice service (Kokoro TTS)
          # runs as a container. Bundling it here means the user never has
          # to install a container runtime by hand.
          runtimeDependencies = [ pkgs.podman ];

          # `runtimeDependencies` is not picked up by the Rust wrapper, so the
          # runtime is put on the PATH explicitly — the app shells out to
          # podman to provision the voice containers.
          makeWrapperArgs = [
            "--prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.podman ]}"
            "--prefix GST_PLUGIN_SYSTEM_PATH_1_0 : ${pkgs.lib.makeSearchPath "lib/gstreamer-1.0" [
              pkgs.gst_all_1.gstreamer
              pkgs.gst_all_1.gst-plugins-base
              pkgs.gst_all_1.gst-plugins-good
              pkgs.gst_all_1.gst-plugins-bad
              pkgs.pipewire
            ]}"
          ];

          meta = {
            description = "AuraDesk desktop productivity application";
            homepage = "https://github.com/RAGton/aura-desk";
            license = pkgs.lib.licenses.mit;
            mainProgram = "auradesk";
            platforms = pkgs.lib.platforms.linux;
          };
        };
      in
      {
        packages = {
          inherit auradesk auradeskMcp;
          "auradesk-mcp" = auradeskMcp;
          default = auradesk;
        };

        devShells.default = pkgs.mkShell {
          nativeBuildInputs = [
            rust
            pkgs.pkg-config
            pkgs.nodejs_22
            pkgs.pnpm
            cargoTauri
          ];

          buildInputs = [
            pkgs.openssl
            pkgs.webkitgtk_4_1
            pkgs.gtk3
            pkgs.glib
            pkgs.cairo
            pkgs.pango
            pkgs.gdk-pixbuf
            pkgs.atk
            pkgs.libsoup_3
            pkgs.libayatana-appindicator
            pkgs.librsvg
            pkgs.curl
            pkgs.wget
            pkgs.file
            pkgs.xdg-utils
            pkgs.binaryen
            pkgs.wayland
            pkgs.wlr-protocols
            pkgs.gst_all_1.gstreamer
            pkgs.gst_all_1.gst-plugins-base
            pkgs.gst_all_1.gst-plugins-good
            pkgs.gst_all_1.gst-plugins-bad
            pkgs.pipewire
          ];

          # Hardening: prevent toolchain leakage from /etc/profile.d etc.
          # Tauri's build scripts use pkg-config correctly; strictDeps is
          # safe for our intended toolchain. If a future crate needs an
          # extra header, fall back by removing this flag with a comment.
          strictDeps = true;

          shellHook = ''
            # Prepend the Nix toolchain bin paths so they win over any
            # system rustup (`~/.cargo/bin`), Hermes-attached
            # `~/.hermes/tools/node-*` or `~/.local/bin` entries that
            # may have been inherited from the parent shell.
            export PATH="${toolchainBin}:$PATH"

            # Toolchain hints for the Tauri build process. Preserve the
            # PKG_CONFIG_PATH populated by Nix's pkg-config setup hook
            # (which includes transitive .dev deps like glib-2.0, cairo,
            # pango, atk, gdk-pixbuf) while prioritizing explicit Tauri deps.
            export PKG_CONFIG_PATH="${pkgConfigPath}''${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
            export LD_LIBRARY_PATH="${devRuntimeLibPath}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
            export RUST_SRC_PATH="${rust}/lib/rustlib/src/rust/src"
            # WebKitGTK 2.54.1 on NVIDIA + Wayland renders black when
            # WEBKIT_DISABLE_COMPOSITING_MODE=1 is set and hits Error 71
            # without WEBKIT_DISABLE_DMABUF_RENDERER=1. Running GTK via
            # XWayland (GDK_BACKEND=x11) with compositing enabled and
            # DMABUF disabled renders all Tauri windows reliably.
            export GDK_BACKEND="''${GDK_BACKEND:-x11}"
            export WEBKIT_DISABLE_DMABUF_RENDERER=1
            export GST_PLUGIN_SYSTEM_PATH_1_0="${pkgs.lib.makeSearchPath "lib/gstreamer-1.0" [
              pkgs.gst_all_1.gstreamer
              pkgs.gst_all_1.gst-plugins-base
              pkgs.gst_all_1.gst-plugins-good
              pkgs.gst_all_1.gst-plugins-bad
              pkgs.pipewire
            ]}''${GST_PLUGIN_SYSTEM_PATH_1_0:+:$GST_PLUGIN_SYSTEM_PATH_1_0}"

            # Friendly warning if flakes are not enabled on the host
            if ! nix show-config 2>/dev/null | grep -q "experimental-features.*flakes"; then
              echo ""
              echo "WARNING: Nix flakes are not enabled on this system."
              echo "Use one of:"
              echo "  nix develop --experimental-features 'nix-command flakes'"
              echo "  (persist in ~/.config/nix/nix.conf:)"
              echo "    experimental-features = nix-command flakes"
              echo ""
            fi

            echo "AuraDesk dev shell ready (Linux-only)"
            echo "  rust: ${rust.version}, node: ${pkgs.nodejs_22.version}, pnpm: ${pkgs.pnpm.version}"
            echo "  cargo-tauri: ${cargoTauri.version}"
            echo "  pnpm: $(which pnpm 2>/dev/null || echo 'NOT IN PATH')"
            echo "  cargo-tauri bin: $(which cargo-tauri 2>/dev/null || echo 'NOT IN PATH')"
          '';
        };

        nixosModules.default = { config, lib, pkgs, ... }:
          let
            cfg = config.programs.auradesk;
            packages = self.packages.${pkgs.stdenv.hostPlatform.system};

            # Container image providing the local Kokoro TTS service.
            voiceImage = "ghcr.io/remsky/kokoro-fastapi-cpu:latest";
            # The container listens on 8880 internally; the image metadata
            # advertises 8000/tcp, which is wrong (the entrypoint runs
            # uvicorn with PORT=8880).
            voiceHostPort = 8925;
            voiceContainerPort = 8880;
            # Speech-to-text (Whisper) service.
            sttImage = "docker.io/fedirz/faster-whisper-server:latest-cpu";
            sttHostPort = 9000;
            sttContainerPort = 8000;
            sttModel = "deepdml/faster-whisper-large-v3-turbo-ct2";
            sttModelSize = "large-v3-turbo";

            # The knowledge service (RAGLight) is installed by the app into
            # its own virtual environment. What the machine has to provide is
            # the toolchain and the shared libraries the wheels need.
            raglightProvider = "ollama";
            raglightVectorStore = "chroma";
            raglightBaseUrl = "http://127.0.0.1:8000";

            # Native libraries the Python wheels of the knowledge service
            # load at runtime. Without them the app installs everything and
            # then fails on the first import.
            raglightRuntimeLibs = with pkgs; [
              stdenv.cc.cc.lib
              zlib
              openssl
              curl
              libxml2
              icu
              readline
              ncurses
              util-linux
              krb5
              zstd
              lz4
              xz
              bzip2
              sqlite
              libffi
              gmp
            ];

            raglightLibPath = pkgs.lib.makeLibraryPath raglightRuntimeLibs;
            raglightPackageSpec =
              if cfg.raglight.vectorStore == "qdrant"
              then "raglight[qdrant]"
              else "raglight[chroma]";

            # Declaratively provision the RAGLight Python 3.12 virtualenv on
            # login so the app sees `installed: true` without manual steps.
            raglightSetup = pkgs.writeShellApplication {
              name = "auradesk-raglight-setup";
              runtimeInputs = [ pkgs.uv pkgs.python312 ];
              text = ''
                DATA_DIR="''${XDG_DATA_HOME:-$HOME/.local/share}/com.ragton.auradesk/raglight"
                VENV_DIR="$DATA_DIR/.venv"
                export LD_LIBRARY_PATH="${raglightLibPath}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

                if [ -x "$VENV_DIR/bin/python" ] && "$VENV_DIR/bin/python" -c "import raglight, fastapi, uvicorn" >/dev/null 2>&1; then
                  echo "auradesk: raglight already installed in $VENV_DIR"
                  exit 0
                fi

                mkdir -p "$DATA_DIR/db"
                echo "auradesk: provisioning raglight (${raglightPackageSpec}) with Python 3.12 in $VENV_DIR"
                uv venv --clear --python "${pkgs.python312}/bin/python3.12" "$VENV_DIR"
                uv pip install --python "$VENV_DIR/bin/python" "${raglightPackageSpec}" fastapi uvicorn
                "$VENV_DIR/bin/python" -c "import raglight, fastapi, uvicorn"
              '';
            };

            # Pulls the voice images into the user's rootless podman store,
            # so the first launch of the app does not wait for a download.
            #
            # The application always runs both services — it speaks and it
            # listens — so both images are fetched unless the speech-to-text
            # one is turned off.
            voiceImages = lib.optionals cfg.voice.stt.enable [
              cfg.voice.stt.image
            ];

            voiceImagePull = pkgs.writeShellApplication {
              name = "auradesk-voice-images";
              runtimeInputs = [ pkgs.podman ];
              text = ''
                for image in ${cfg.voice.image} ${lib.concatStringsSep " " voiceImages}; do
                  if podman image exists "$image"; then
                    echo "auradesk: $image already present"
                  else
                    echo "auradesk: pulling $image"
                    podman pull "$image" || echo "auradesk: failed to pull $image"
                  fi
                done
              '';
            };
          in
          {
            options.programs.auradesk = {
              enable = lib.mkEnableOption "AuraDesk desktop application";
              package = lib.mkOption {
                type = lib.types.package;
                default = packages.auradesk;
                description = "AuraDesk package to install.";
              };
              mcp = {
                enable = lib.mkEnableOption "AuraDesk MCP server";
                package = lib.mkOption {
                  type = lib.types.package;
                  default = packages."auradesk-mcp";
                  description = "AuraDesk MCP package to install.";
                };
              };
              voice = {
                enable = lib.mkEnableOption "AuraDesk local voice service (Kokoro TTS)";
                image = lib.mkOption {
                  type = lib.types.str;
                  default = voiceImage;
                  description = "Container image providing the local voice service.";
                };
                port = lib.mkOption {
                  type = lib.types.port;
                  default = voiceHostPort;
                  description = "Host port the voice service is published on (loopback only).";
                };
                pullImages = lib.mkOption {
                  type = lib.types.bool;
                  default = true;
                  description = ''
                    Pull the voice images into the user's rootless podman
                    store at login, so the first launch of the application
                    does not wait for a download of about a gigabyte.
                  '';
                };
                stt = {
                  enable = lib.mkOption {
                    type = lib.types.bool;
                    default = true;
                    description = ''
                      The application always listens as well as it speaks, so
                      the speech-to-text service is on by default. Turning it
                      off keeps the image from being fetched.
                    '';
                  };
                  image = lib.mkOption {
                    type = lib.types.str;
                    default = sttImage;
                    description = "Container image providing the local speech-to-text service.";
                  };
                  port = lib.mkOption {
                    type = lib.types.port;
                    default = sttHostPort;
                    description = "Host port the speech-to-text service is published on (loopback only).";
                  };
                  model = lib.mkOption {
                    type = lib.types.str;
                    default = sttModel;
                    description = "Whisper model used for transcription.";
                  };
                  modelSize = lib.mkOption {
                    type = lib.types.str;
                    default = sttModelSize;
                    description = "Model size label expected by the speech-to-text server.";
                  };
                };
              };
              raglight = {
                enable = lib.mkEnableOption ''
                  AuraDesk local knowledge service (RAGLight). Declares the
                  toolchain the app needs to install the service and the
                  folders it indexes.
                '';
                autoInstall = lib.mkOption {
                  type = lib.types.bool;
                  default = true;
                  description = ''
                    Provision the isolated RAGLight Python 3.12 virtual
                    environment declaratively at user login via uv.
                  '';
                };
                provider = lib.mkOption {
                  type = lib.types.str;
                  default = raglightProvider;
                  description = "Embedding/LLM provider the knowledge service uses.";
                };
                vectorStore = lib.mkOption {
                  type = lib.types.str;
                  default = raglightVectorStore;
                  description = "Vector store the knowledge service uses (chroma or qdrant).";
                };
                baseUrl = lib.mkOption {
                  type = lib.types.str;
                  default = raglightBaseUrl;
                  description = "Address the knowledge service listens on.";
                };
                folders = lib.mkOption {
                  type = lib.types.listOf lib.types.str;
                  default = [ ];
                  description = ''
                    Folders the knowledge service indexes. Declared here so
                    the installation knows what the machine knows; a folder
                    chosen by hand in Settings wins over this list.
                  '';
                };
              };
            };

            config = lib.mkIf cfg.enable {
              environment.systemPackages = [ cfg.package ]
                ++ lib.optional cfg.mcp.enable cfg.mcp.package
                # The knowledge service uses Python 3.12 (for prebuilt
                # chromadb/raglight wheels); `uv` is its fast path and
                # `python312` its fallback.
                ++ lib.optionals cfg.raglight.enable [
                  pkgs.uv
                  pkgs.python312
                ];

              # The voice stack needs a container runtime. Enabling it here
              # removes the "install Podman first" step from the user's
              # checklist.
              #
              # The containers themselves are started by the application, as
              # the desktop user, with a rootless podman: the app then reuses
              # whatever is already running. A systemd unit would own the
              # same host port as a second, rootful podman store and the two
              # would fight over it.
              virtualisation.podman.enable = lib.mkIf cfg.voice.enable true;

              # The images are pulled into the USER's rootless store, because
              # that is the store the application uses. A system unit would
              # fill the rootful store instead, and the app would still
              # download everything.
              systemd.user.services.auradesk-voice-images = lib.mkIf
                (cfg.voice.enable && cfg.voice.pullImages)
                {
                  description = "Fetch the AuraDesk voice container images";
                  wantedBy = [ "default.target" ];
                  serviceConfig = {
                    Type = "oneshot";
                    RemainAfterExit = true;
                    ExecStart = lib.getExe voiceImagePull;
                  };
                };

              # Provision the isolated Python 3.12 virtualenv with raglight
              # declaratively at login so the user never hits "Not installed".
              systemd.user.services.auradesk-raglight-setup = lib.mkIf
                (cfg.raglight.enable && cfg.raglight.autoInstall)
                {
                  description = "Provision AuraDesk RAGLight Python 3.12 environment";
                  wantedBy = [ "default.target" ];
                  after = [ "network-online.target" ];
                  serviceConfig = {
                    Type = "oneshot";
                    RemainAfterExit = true;
                    ExecStart = lib.getExe raglightSetup;
                  };
                };

              # The wheels of the knowledge service load native libraries
              # that NixOS does not ship in the default paths.
              programs.nix-ld = lib.mkIf cfg.raglight.enable {
                enable = true;
                libraries = raglightRuntimeLibs;
              };

              # What the machine declares about the knowledge service. The
              # app reads these and uses them while the reader has not
              # chosen differently in Settings.
              environment.sessionVariables = lib.mkMerge (
                lib.optionals cfg.raglight.enable [
                  {
                    AURADESK_RAGLIGHT_ENABLED = "true";
                    AURADESK_RAGLIGHT_BASE_URL = cfg.raglight.baseUrl;
                    AURADESK_RAGLIGHT_PROVIDER = cfg.raglight.provider;
                    AURADESK_RAGLIGHT_VECTOR_STORE = cfg.raglight.vectorStore;
                    AURADESK_RAGLIGHT_PYTHON = "${pkgs.python312}/bin/python3.12";
                    AURADESK_RAGLIGHT_LD_LIBRARY_PATH = raglightLibPath;
                  }
                ]
                ++ lib.optional
                  (cfg.raglight.enable && cfg.raglight.folders != [ ])
                  {
                    AURADESK_RAGLIGHT_FOLDERS =
                      lib.concatStringsSep ";" cfg.raglight.folders;
                  }
              );
            };
          };
      });
}
