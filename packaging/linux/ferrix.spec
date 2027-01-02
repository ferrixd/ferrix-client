# Called by `cargo xtask package rpm`, which has already built the files:
# `tree` is the directory with them.
%global debug_package %{nil}

Name:           ferrix
Version:        %{ferrix_version}
Release:        1%{?dist}
Summary:        Chat on IRC
# There is no decision yet; see the README.
License:        LicenseRef-Undecided
URL:            https://github.com/ferrixd/ferrix-client
Requires:       qt6-qtdeclarative%{?_isa}
Requires:       qt6-qtwayland%{?_isa}
Recommends:     qt6-qtmultimedia%{?_isa}

%description
A native IRC client, made for ferrixd and useful with any other server.
There is no browser inside, no telemetry, and no service in between.

%install
cp -a %{tree}/. %{buildroot}

%files
%{_bindir}/ferrix
%{_datadir}/applications/chat.ferrix.Ferrix.desktop
%{_datadir}/metainfo/chat.ferrix.Ferrix.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/chat.ferrix.Ferrix.*
%{_datadir}/doc/ferrix
