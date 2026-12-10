{
  description = "NE:ONE Play - Rust + GPUI (Native & Web) IATA ONE Record 2026-07 Client";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f {
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
      });
    in
    {
      devShells = forAllSystems ({ pkgs }:
        let
          rustToolchain = pkgs.rust-bin.stable.latest.default.override {
            extensions = [ "rust-src" "rust-analyzer" "clippy" "rustfmt" ];
            targets = [ "wasm32-unknown-unknown" ];
          };
          linuxLibs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (with pkgs; [
            vulkan-loader
            wayland
            libxkbcommon
            libx11
            libxcursor
            libxi
            libxrandr
            libxcb
            fontconfig
            freetype
            openssl
            dbus
          ]);
        in
        {
          default = pkgs.mkShell {
            nativeBuildInputs = with pkgs; [
              rustToolchain
              pkg-config
              clang
              cmake
              trunk
              wasm-bindgen-cli
              binaryen
              git
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ mold ];

            buildInputs = linuxLibs;

            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath linuxLibs;
            RUST_BACKTRACE = "1";
          };
        });
    };
}
