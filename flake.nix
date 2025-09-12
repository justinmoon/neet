{
  description = "NEET - P2P calling via Nostr";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };
        
        rustToolchain = pkgs.rust-bin.stable.latest.default.override {
          extensions = [ "rust-src" "rust-analyzer" ];
        };

      in
      {
        devShells.default = pkgs.mkShell {
          buildInputs = with pkgs; [
            # Rust toolchain
            rustToolchain
            
            # Build tools
            pkg-config
            cmake
            libtool
            autoconf
            automake
            
            # Database
            sqlite
            
            # Core libraries
            openssl
            
            # Development tools
            cargo-watch
            cargo-edit
            
          ] ++ lib.optionals stdenv.isDarwin [
            # MacOS specific
            libiconv
          ] ++ lib.optionals stdenv.isLinux [
            # Linux audio
            alsa-lib
            alsa-lib.dev
            libpulseaudio
            pipewire
            jack2
          ];
          
          shellHook = ''
            echo "╔══════════════════════════════════════╗"
            echo "║   NEET Development Environment       ║"
            echo "║   P2P calling via Nostr              ║"
            echo "╚══════════════════════════════════════╝"
            echo ""
            echo "🦀 Rust: $(rustc --version | cut -d' ' -f2)"
            echo "📦 Cargo: $(cargo --version | cut -d' ' -f2)"
            echo ""
            echo "Quick start commands:"
            echo "  cargo build              # Build the project"
            echo "  cargo test               # Run tests"
            echo ""
            echo "NEET CLI commands:"
            echo "  cargo run --bin neet-cli -- init         # Initialize identity"
            echo "  cargo run --bin neet-cli -- publish      # Publish contact info"
            echo "  cargo run --bin neet-cli -- listen       # Listen for calls"
            echo "  cargo run --bin neet-cli -- call <npub>  # Call someone"
            echo "  cargo run --bin neet-cli -- whoami       # Show your npub"
            echo ""
            echo "Audio testing:"
            echo "  cargo run --bin neet-cli -- list-devices # List audio devices"
            echo "  cargo run --bin neet-cli -- feedback     # Test audio loop"
            echo ""
            
            # Set up environment variables for MacOS
            ${if pkgs.stdenv.isDarwin then ''
              export LIBTOOL="glibtool"
              export LIBTOOLIZE="glibtoolize"
              
              # Add brew's libtool to PATH if it exists
              if [ -d "/opt/homebrew/opt/libtool/libexec/gnubin" ]; then
                export PATH="/opt/homebrew/opt/libtool/libexec/gnubin:$PATH"
              fi
              
              # Try to find automake from brew
              if [ -d "/opt/homebrew/opt/automake/bin" ]; then
                export PATH="/opt/homebrew/opt/automake/bin:$PATH"
              fi
            '' else ""}
          '';
          
          # Environment variables
          RUST_BACKTRACE = 1;
          RUST_LOG = "info";
          PKG_CONFIG_PATH = "${pkgs.openssl.dev}/lib/pkgconfig";
        };
      });
}