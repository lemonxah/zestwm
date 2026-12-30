%global debug_package %{nil}
%{!?cargo_target:%global cargo_target target}

Name:           zestwm
Version:        0.1.12
Release:        1%{?dist}
Summary:        Tiling Wayland compositor

License:        MIT
URL:            https://github.com/lemonxah/zestwm
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  rust >= 1.97
BuildRequires:  cargo >= 1.97
BuildRequires:  gcc
BuildRequires:  git-core
BuildRequires:  pkg-config
BuildRequires:  libinput-devel
BuildRequires:  libseat-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  mesa-libgbm-devel
BuildRequires:  systemd-devel

Requires:       fontconfig
Requires:       libglvnd-egl
Requires:       libglvnd-gles
Requires:       libwayland-client
Requires:       libwayland-egl
Requires:       libwayland-server
Requires:       xorg-x11-server-Xwayland
Recommends:     libX11
Recommends:     libX11-xcb
Recommends:     libxcb
Recommends:     libXcursor
Recommends:     libXfixes
Recommends:     libXi
Recommends:     libxkbcommon-x11
Recommends:     mesa-dri-drivers
Recommends:     slurp
Recommends:     xdg-desktop-portal-gtk
Recommends:     xdg-desktop-portal-wlr

%description
A compositor that tiles windows, with floating and fullscreen windows, X11
programs, workspaces, several screens and changeable shortcuts. zwmctl controls
it from the command line. It runs on the screens, in a window of another
session, or without screens for tests.

%prep
%autosetup

%build
export CARGO_TARGET_DIR=%{cargo_target}
export RUSTFLAGS="${RUSTFLAGS/-Cdebuginfo=2/-Cdebuginfo=0}"
cargo build --release --locked --features dials

%install
pkg/stage.sh %{buildroot}%{_prefix} %{cargo_target}/release
rm -r %{buildroot}%{_docdir}/zestwm

%files
%license LICENSE
%doc README.md
%{_bindir}/zestwm
%{_bindir}/zestwm-watch
%{_bindir}/zwmctl
%dir %{_datadir}/zestshell
%dir %{_datadir}/zestshell/settings
%{_datadir}/zestshell/settings/zestwm.toml
%{_datadir}/wayland-sessions/zestwm.desktop
%dir %{_datadir}/xdg-desktop-portal
%{_datadir}/xdg-desktop-portal/zestwm-portals.conf
%dir %{_datadir}/xdg-desktop-portal/portals
%{_datadir}/xdg-desktop-portal/portals/zestwm.portal
%{_prefix}/lib/systemd/user/zestwm-session.target
%dir %{_sysconfdir}/xdg/xdg-desktop-portal-wlr
%config(noreplace) %{_sysconfdir}/xdg/xdg-desktop-portal-wlr/zestwm
