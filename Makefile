.PHONY: deb

# Builds target/debian/prayer-glance_<version>-1_amd64.deb. Needs `cargo install cargo-deb`, Rust
# 1.89 or newer and the GTK4 and libadwaita development files. Build on the oldest Ubuntu you want
# to support (22.04), because a package built on a newer one will not install on an older one.
deb:
	cargo build --release --workspace
	cargo deb -p prayer-tray --no-build
