# The port for the tree of FreeBSD, as net-im/ferrix. `cargo xtask package port`
# adds the list of crates; `make makesum` in the tree then writes `distinfo`.
# It builds from a tag on GitHub, so it works once there is a release.

PORTNAME=	ferrix
DISTVERSIONPREFIX=	v
DISTVERSION=	@version@
CATEGORIES=	net-im

MAINTAINER=	ports@FreeBSD.org
COMMENT=	Native IRC client for ferrixd and any other server
WWW=		https://github.com/ferrixd/ferrix-client

LICENSE=	APACHE20 MIT
LICENSE_COMB=	dual
LICENSE_FILE_APACHE20=	${WRKSRC}/LICENSE-APACHE
LICENSE_FILE_MIT=	${WRKSRC}/LICENSE-MIT

BUILD_DEPENDS=	cmake:devel/cmake-core \
		gmake:devel/gmake
LIB_DEPENDS=	libvpx.so:multimedia/libvpx \
		libhidapi.so:comms/hidapi \
		libdbus-1.so:devel/dbus \
		libasound.so:audio/alsa-lib \
		libpulse.so:audio/pulseaudio

USES=		cargo gl llvm:build perl5 pkgconfig qt:6
USE_GL=		gl opengl
USE_PERL5=	build
USE_QT=		base declarative multimedia wayland tools:build

USE_GITHUB=	yes
GH_ACCOUNT=	ferrixd
GH_PROJECT=	ferrix-client

CARGO_BUILD_ARGS=	-p ferrix-app
CARGO_INSTALL=	no
CXXFLAGS+=	-I${LOCALBASE}/include

PLIST_FILES=	bin/ferrix \
		share/applications/chat.ferrix.Ferrix.desktop \
		share/icons/hicolor/256x256/apps/chat.ferrix.Ferrix.png \
		share/icons/hicolor/scalable/apps/chat.ferrix.Ferrix.svg \
		share/metainfo/chat.ferrix.Ferrix.metainfo.xml

do-install:
	${INSTALL_PROGRAM} ${CARGO_TARGET_DIR}/release/ferrix-app ${STAGEDIR}${PREFIX}/bin/ferrix
	${MKDIR} ${STAGEDIR}${PREFIX}/share/applications ${STAGEDIR}${PREFIX}/share/metainfo \
		${STAGEDIR}${PREFIX}/share/icons/hicolor/256x256/apps \
		${STAGEDIR}${PREFIX}/share/icons/hicolor/scalable/apps
	${INSTALL_DATA} ${WRKSRC}/packaging/linux/chat.ferrix.Ferrix.desktop ${STAGEDIR}${PREFIX}/share/applications
	${INSTALL_DATA} ${WRKSRC}/packaging/linux/chat.ferrix.Ferrix.metainfo.xml ${STAGEDIR}${PREFIX}/share/metainfo
	${INSTALL_DATA} ${WRKSRC}/packaging/linux/icon.png \
		${STAGEDIR}${PREFIX}/share/icons/hicolor/256x256/apps/chat.ferrix.Ferrix.png
	${INSTALL_DATA} ${WRKSRC}/packaging/icon.svg \
		${STAGEDIR}${PREFIX}/share/icons/hicolor/scalable/apps/chat.ferrix.Ferrix.svg

.include <bsd.port.mk>
