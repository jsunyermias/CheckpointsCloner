# RPM package of Checkpoints Cloner. Builds from the release archive of the tag;
# the release workflow (.github/workflows/packages.yml) puts it in SOURCES.
Name:           checkpoints-cloner
Version:        0.1.0
Release:        1%{?dist}
Summary:        Manage Snapper snapshot backups made with snbk
License:        GPL-3.0-or-later
URL:            https://github.com/jsunyermias/CheckpointsCloner
Source0:        https://github.com/jsunyermias/CheckpointsCloner/archive/v%{version}/CheckpointsCloner-%{version}.tar.gz

BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
BuildRequires:  make
BuildRequires:  gettext
BuildRequires:  python3
BuildRequires:  pkgconfig(gtk4) >= 4.14
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
Requires:       gtk4 >= 4.14
Requires:       libadwaita >= 1.5
Requires:       snapper-backup
Requires:       python3
Requires:       polkit

%description
Manage Snapper snapshot backups made with snbk. A GNOME application; administrative operations go through
a Polkit helper.

# Cargo builds an already stripped binary
%global debug_package %{nil}

%prep
%autosetup -n CheckpointsCloner-%{version}

%build
%make_build PREFIX=%{_prefix} LIBEXECDIR=%{_libexecdir} LOCALEDIR=%{_datadir}/locale

%install
%make_install PREFIX=%{_prefix} LIBEXECDIR=%{_libexecdir} LOCALEDIR=%{_datadir}/locale
%find_lang snbk-gtk

%files -f snbk-gtk.lang
%license LICENSE
%doc README.md
%{_bindir}/snbk-gtk
%{_libexecdir}/checkpoints-cloner-admin
%{_datadir}/polkit-1/actions/io.github.jsunyermias.CheckpointsCloner.admin.policy
%{_datadir}/applications/io.github.jsunyermias.CheckpointsCloner.desktop
%{_datadir}/metainfo/io.github.jsunyermias.CheckpointsCloner.metainfo.xml
%{_datadir}/icons/hicolor/*/*/*.*

%changelog
* Mon Dec 21 2026 jsunyermias - 0.1.0-1
- First release
