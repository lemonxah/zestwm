version := `grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)"/\1/'`
features := `pkg-config --atleast-version=1.26 libinput && echo --features dials || true`

[doc("List the recipes")]
default:
    @just --list

[doc("Show the current version")]
current:
    @echo "{{version}}"

[doc("Build the release programs")]
build:
    cargo build --release --locked {{features}}

[doc("Run zestwm in a window: just run [COMMAND]")]
run *command:
    cargo run --locked {{features}} --bin zestwm -- {{command}}

[doc("Check the format and the lints")]
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked {{features}} -- -D warnings

[doc("Run all tests")]
test:
    cargo test --workspace --locked {{features}}

[doc("Try the real session in virtual machines: just test-vm [basics] [monitors] [console] [restart] [crash] [zoom] [pointer] [capture] [gamma] [cards] [devices]")]
test-vm *scenarios: build
    cd tests/vm && python3 run.py {{scenarios}}

[doc("Copy the settings protocol from the zestshell folder beside this one")]
sync-settings:
    cp ../zestshell/crates/settings-protocol/src/*.rs crates/settings-protocol/src/
    git diff --stat -- crates/settings-protocol

[doc("Build the Arch package from the files in this folder into target/package")]
package:
    pkg/arch/build-local.sh

[doc("Build the Arch package and install it with pacman")]
install: package
    cd target/package && sudo pacman -U $(makepkg --packagelist)

[doc("Remove the installed Arch package")]
uninstall:
    sudo pacman -R zestwm

[doc("Copy the built files without a package, for other distributions: just install-files [PREFIX]")]
install-files prefix="/usr/local": build
    sudo pkg/stage.sh {{quote(prefix)}}

[doc("Build the tarball, Debian and RPM packages in containers: target/packages")]
packages:
    pkg/build-all.sh

[doc("Release a version: just release [--alpha | --beta] [VERSION] [--dry-run]")]
release *args:
    @pkg/release.sh {{args}}

[doc("Upload the released version to the Ubuntu PPA: just ppa [--rev N] [--no-upload] [--dry-run]")]
ppa *args:
    @pkg/deb/release-ppa.sh {{args}}

[doc("Push the released version to the AUR, which just release already does for stable versions: just aur [--build] [--no-push]")]
aur *args:
    @pkg/arch/release-aur.sh {{args}}
