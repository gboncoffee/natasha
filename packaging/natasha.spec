# Natasha: an editor of hypertext documents that understands what they say,
# drawn by casement.
#
# Built by packaging/build-rpm.sh, which fills in @VERSION@ and makes the
# source tarball: Natasha with every crate vendored (casement, the library it
# is drawn with, among them), so the build needs no network (mock works).

# Rust builds carry no debuginfo package here.
%global debug_package %{nil}

Name:           natasha
Version:        @VERSION@
Release:        1%{?dist}
Summary:        Editor of hypertext documents that understands what they say

# Natasha and casement are MIT; the crates vendored in the source carry their
# own licenses, listed in LICENSE.dependencies. The SystemVerilog highlighting
# queries built into the program are MIT too.
License:        MIT
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo >= 1.88
BuildRequires:  rust >= 1.88
BuildRequires:  gcc
BuildRequires:  desktop-file-utils

# Loaded at run time (dlopen), so not found by rpm on its own: fonts through
# fontconfig, the window through Wayland and xkbcommon, drawing through Vulkan.
Requires:       fontconfig
Requires:       liberation-sans-fonts
Requires:       liberation-mono-fonts
Requires:       libxkbcommon
Requires:       libwayland-client
Requires:       vulkan-loader
Requires:       hicolor-icon-theme
Recommends:     mesa-vulkan-drivers
# For X11 sessions.
Recommends:     libX11
Recommends:     libXcursor
Recommends:     libXi
Recommends:     libXrandr
# Files that are not documents are opened by the desktop's own program.
Recommends:     xdg-utils

%description
Natasha edits hypertext documents: text with markup written like HTML
(titles, lists, checklists, links, anchors, emphasis and code), shown
formatted and edited in place. It knows what the formatting means: the
document's outline, its tasks, where its links go and which lead nowhere,
and which documents link to it. Blocks of code are highlighted and edited
as code, run as shell or tangled into their files; documents are exported
as Markdown, HTML or a website. The program, natasha, opens the window
without arguments and runs a command with them (see natasha help).

%prep
%autosetup -n %{name}-%{version}
# Beside Natasha's, under a name that says whose it is.
cp -p crates/natasha-syntax/queries/systemverilog/LICENSE LICENSE.systemverilog

%build
cargo build --release --frozen --offline -p natasha-gui

%install
install -Dpm 0755 target/release/natasha-gui %{buildroot}%{_bindir}/natasha
desktop-file-install --dir=%{buildroot}%{_datadir}/applications data/natasha.desktop
for icon in data/icons/hicolor/*/apps/natasha.png; do
    size=$(basename "$(dirname "$(dirname "$icon")")")
    install -Dpm 0644 "$icon" %{buildroot}%{_datadir}/icons/hicolor/$size/apps/natasha.png
done

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/natasha.desktop

%files
%license LICENSE.dependencies LICENSE.systemverilog
%doc README.md
%{_bindir}/natasha
%{_datadir}/applications/natasha.desktop
%{_datadir}/icons/hicolor/*/apps/natasha.png

%changelog
* Tue Dec 15 2026 Gabriel de Brito <me@gboncoffee.dev.br> - 0.1.0-1
- First package: the window and the command line as natasha, its menu entry and icon
