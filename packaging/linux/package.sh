#!/usr/bin/env bash
# Build and package Quatrelle for Linux (<arch> is x86_64 or aarch64, or riscv64 when cross-compiling):
#
#   $DIST/quatrelle-<version>-linux-<arch>.AppImage  any distro with glibc >= the build host's
#   $DIST/quatrelle-<version>-linux-<arch>.AppImage.zsync  delta updates (needs zsyncmake)
#   $DIST/quatrelle-<version>-linux-<arch>.deb       Debian, Ubuntu, Mint, Pop!_OS, ...
#   $DIST/quatrelle-<version>-linux-<arch>.rpm       Fedora, openSUSE, RHEL, ...
#   $DIST/quatrelle-<version>-linux-<arch>.tar.gz    plain FHS-style tree (bin/, share/)
#
# Usage: packaging/linux/package.sh [--skip-build] [--formats "appimage deb rpm tar"]
#
# Needs: cargo; nfpm for deb/rpm (https://nfpm.goreleaser.com); appimagetool for the AppImage
# (a pinned release, downloaded into $CARGO_TARGET_DIR and hash-checked if not on PATH). Build on an old distro (CI: Ubuntu 22.04,
# glibc 2.35) so the binaries run on newer ones. Optional: desktop-file-validate, appstreamcli,
# zsyncmake (the zsync package) for the AppImage's .zsync.
set -euo pipefail
# shellcheck source=../common.sh
. "$(dirname "${BASH_SOURCE[0]}")/../common.sh"
HERE="$ROOT/packaging/linux"
APP_ID=ai.storyteller.quatrelle

SKIP_BUILD=0
FORMATS="appimage deb rpm tar"
while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="$2"; shift 2 ;;
    -h | --help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  riscv64) DEB_ARCH=riscv64 ;;
  x86_64) DEB_ARCH=amd64 ;;
  aarch64 | arm64) ARCH=aarch64; DEB_ARCH=arm64 ;;
  *) echo "unsupported architecture $ARCH" >&2; exit 2 ;;
esac
export QUATRELLE_MAINTAINER="${QUATRELLE_MAINTAINER:-Didier Gaudin <didier.gaudin@gmail.com>}"
BASENAME="quatrelle-$VERSION-linux-$ARCH"

echo "==> Quatrelle $VERSION for Linux $ARCH ($FORMATS)"

if [ "$SKIP_BUILD" = 0 ]; then
  if [ -n "${CROSS_TARGET:-}" ]; then
    (cd "$ROOT" && cargo build --release --locked -p quatrelle -p quatrelle-cli --target "$CROSS_TARGET")
  else
    (cd "$ROOT" && cargo build --release --locked -p quatrelle -p quatrelle-cli)
  fi
fi
BIN="$CARGO_TARGET_DIR/${CROSS_TARGET:+$CROSS_TARGET/}release"
WORK="$CARGO_TARGET_DIR/linux-package"
STAGE="$WORK/root"
rm -rf "$WORK"

# ---- stage an FHS tree (shared by every format) -------------------------------------------------
install -Dm755 "$BIN/quatrelle" "$STAGE/usr/bin/quatrelle"
install -Dm755 "$BIN/quatrelle-cli" "$STAGE/usr/bin/quatrelle-cli"
"${CROSS_COMPILE:-}strip" "$STAGE/usr/bin/quatrelle" "$STAGE/usr/bin/quatrelle-cli" 2>/dev/null || true
install -Dm644 "$HERE/$APP_ID.desktop" "$STAGE/usr/share/applications/$APP_ID.desktop"
# What .msg files are, which the system's own list doesn't say.
install -Dm644 "$HERE/$APP_ID.mime.xml" "$STAGE/usr/share/mime/packages/$APP_ID.xml"
mkdir -p "$STAGE/usr/share/metainfo"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$QUATRELLE_BUILD_DATE/g" \
  "$HERE/$APP_ID.metainfo.xml.in" >"$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
mkdir -p "$STAGE/usr/share/icons"
cp -R "$ROOT/assets/app-icon/hicolor" "$STAGE/usr/share/icons/"
mkdir -p "$STAGE/usr/share/doc/quatrelle"
copy_docs "$STAGE/usr/share/doc/quatrelle"

if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$STAGE/usr/share/applications/$APP_ID.desktop"
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net --explain "$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
fi

has() { case " $FORMATS " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

# ---- .tar.gz ------------------------------------------------------------------------------------
if has tar; then
  mkdir -p "$WORK/tar"
  cp -R "$STAGE/usr" "$WORK/tar/$BASENAME"
  tar -C "$WORK/tar" -czf "$DIST/$BASENAME.tar.gz" "$BASENAME"
  echo "wrote $DIST/$BASENAME.tar.gz"
fi

# ---- .deb / .rpm --------------------------------------------------------------------------------
if has deb || has rpm; then
  command -v nfpm >/dev/null || { echo "error: nfpm not found (https://nfpm.goreleaser.com/docs/install/)" >&2; exit 1; }
  export VERSION
  export NFPM_ARCH="$DEB_ARCH"
  # The oldest glibc the binaries run on: the build host's (craft-common-actions sets 2.39 for
  # riscv64, built on Ubuntu 24.04), 2.35 for builds on Ubuntu 22.04.
  export GLIBC_FLOOR="${GLIBC_FLOOR:-2.35}"
  # nfpm expands env vars in fields like `version` and `arch`, but not in `contents[].src`.
  sed "s|\${STAGE}|$STAGE|g" "$HERE/nfpm.yaml" >"$WORK/nfpm.yaml"
  # nfpm writes a variable that isn't set as nothing, without a word: test builds 78 to 80 asked
  # for libc.so.6(GLIBC_)(64bit), which nothing provides, so dnf refused them. Each one named
  # must be set. (The single quotes are meant: they match the text `${NAME}`.)
  # shellcheck disable=SC2016
  for var in $(grep -o '\${[A-Za-z_]*}' "$WORK/nfpm.yaml" | tr -d '${}' | sort -u); do
    if [ -z "${!var:-}" ]; then
      echo "error: nfpm.yaml uses \${$var}, which isn't set" >&2
      exit 1
    fi
  done
  if ! [[ "$GLIBC_FLOOR" =~ ^[0-9]+\.[0-9]+$ ]]; then
    echo "error: GLIBC_FLOOR is '$GLIBC_FLOOR', not a glibc version like 2.35" >&2
    exit 1
  fi
  for fmt in deb rpm; do
    if has "$fmt"; then (cd "$ROOT" && nfpm package -f "$WORK/nfpm.yaml" -p "$fmt" -t "$DIST/$BASENAME.$fmt"); fi
  done
fi

# ---- AppImage -----------------------------------------------------------------------------------
# The X11 keyboard libraries the window loads at run time (winit, through xkbcommon-dl), which a
# desktop may lack: without them the window can't open (the AppImage catalog's test machine has
# none). They go in usr/lib/quatrelle, where the binary looks first (its RPATH:
# apps/quatrelle/build.rs), with their copyright notices. libxkbcommon itself and libxcb are on
# every desktop and stay the system's, so a newer system keeps its own. A Debian or Ubuntu host
# (the release's) takes them from its apt archive, signed, so the notices come with them; another
# host takes its own copies.
bundle_x11_keyboard() {
  local lib="$1/usr/lib/quatrelle" docs="$1/usr/share/doc/quatrelle/libraries"
  if [ -n "${CROSS_TARGET:-}" ]; then
    warn "cross build: the AppImage carries no X11 keyboard libraries"
    return
  fi
  mkdir -p "$lib" "$docs"
  local pairs=("libxkbcommon-x11.so.0 libxkbcommon-x11-0" "libxcb-xkb.so.1 libxcb-xkb1")
  local pair soname pkg found
  if [ -f /etc/debian_version ] && command -v apt-get >/dev/null && command -v dpkg-deb >/dev/null; then
    local debs="$WORK/debs"
    mkdir -p "$debs"
    for pair in "${pairs[@]}"; do
      read -r soname pkg <<<"$pair"
      (cd "$debs" && apt-get download "$pkg")
      dpkg-deb -x "$debs/${pkg}"_*.deb "$debs/$pkg"
      found="$(find "$debs/$pkg" -name "$soname" -print -quit)"
      if [ -z "$found" ]; then
        echo "error: $pkg has no $soname" >&2
        exit 1
      fi
      cp -L "$found" "$lib/$soname"
      cp "$debs/$pkg/usr/share/doc/$pkg/copyright" "$docs/$pkg.copyright"
    done
  else
    local tag
    case "$ARCH" in x86_64) tag="x86-64" ;; aarch64) tag="AArch64" ;; *) tag="$ARCH" ;; esac
    for pair in "${pairs[@]}"; do
      read -r soname pkg <<<"$pair"
      found="$(/sbin/ldconfig -p | awk -v n="$soname" -v t="$tag" '$1 == n && index($0, t) && !f { print $NF; f = 1 }')"
      if [ -z "$found" ]; then
        echo "error: $soname is not installed (Debian/Ubuntu: $pkg; Fedora: libxkbcommon-x11, libxcb)" >&2
        exit 1
      fi
      cp -L "$found" "$lib/$soname"
      warn "$soname taken from this host; its copyright notice is not added"
    done
  fi
  chmod 644 "$lib"/*
}

if has appimage; then
  APPIMAGETOOL_VERSION=1.9.1
  # appimagetool would otherwise embed type2-runtime's `continuous` build, unchecked.
  RUNTIME_VERSION=20251108
  case "$ARCH" in
    x86_64)
      APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
      RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
      ;;
    aarch64)
      APPIMAGETOOL_SHA256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
      RUNTIME_SHA256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
      ;;
    *) APPIMAGETOOL_SHA256='' RUNTIME_SHA256='' ;;
  esac
  if [ -z "$RUNTIME_SHA256" ]; then
    echo "no pinned AppImage runtime for $ARCH" >&2
    exit 2
  fi
  # Downloads $1 to $3 once and checks it against SHA-256 $2, the cached copy again on every run.
  fetch_pinned() {
    if [ ! -x "$3" ]; then
      curl --proto '=https' -fsSL -o "$3.download" "$1"
      printf '%s  %s\n' "$2" "$3.download" | sha256sum -c -
      chmod 755 "$3.download"
      mv "$3.download" "$3"
    fi
    printf '%s  %s\n' "$2" "$3" | sha256sum -c -
  }
  APPDIR="$WORK/Quatrelle.AppDir"
  cp -R "$STAGE" "$APPDIR"
  ln -s usr/bin/quatrelle "$APPDIR/AppRun"
  cp "$HERE/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
  cp "$ROOT/assets/app-icon/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/$APP_ID.png"
  ln -s "$APP_ID.png" "$APPDIR/.DirIcon"
  bundle_x11_keyboard "$APPDIR"

  TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
  if [ -z "$TOOL" ]; then
    if [ -z "$APPIMAGETOOL_SHA256" ]; then
      echo "no pinned appimagetool for $ARCH; set APPIMAGETOOL or put appimagetool on PATH" >&2
      exit 2
    fi
    TOOL="$CARGO_TARGET_DIR/appimagetool-$APPIMAGETOOL_VERSION-$ARCH.AppImage"
    fetch_pinned "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-$ARCH.AppImage" \
      "$APPIMAGETOOL_SHA256" "$TOOL"
  fi
  RUNTIME="$CARGO_TARGET_DIR/appimage-runtime-$RUNTIME_VERSION-$ARCH"
  fetch_pinned "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-$ARCH" \
    "$RUNTIME_SHA256" "$RUNTIME"
  # Absolute, because appimagetool runs in $DIST below (CARGO_TARGET_DIR or APPIMAGETOOL may be
  # relative).
  OUT="$(cd "$DIST" && pwd)/$BASENAME.AppImage"
  APPDIR="$(cd "$APPDIR" && pwd)"
  TOOL="$(cd "$(dirname "$TOOL")" && pwd)/$(basename "$TOOL")"
  RUNTIME="$(cd "$(dirname "$RUNTIME")" && pwd)/$(basename "$RUNTIME")"
  # A .zsync left by an earlier run would hide a missing zsyncmake and describe another file.
  rm -f "$OUT.zsync"
  # Update information: AppImageUpdate, AppImageLauncher and the like read it from the file and
  # fetch only the blocks that changed in a newer release, through the .zsync published next to
  # each AppImage on GitHub Releases. `latest` is the newest published release that is not a
  # pre-release. A fork's builds point at its own releases through GITHUB_REPOSITORY.
  REPO="${GITHUB_REPOSITORY:-dgaudin/quatrelle}"
  UPDATE_INFO="gh-releases-zsync|${REPO%%/*}|${REPO#*/}|latest|quatrelle-*-linux-$ARCH.AppImage.zsync"
  # Extract-and-run: works without FUSE (containers, CI). The output embeds the pinned static
  # runtime, so users don't need libfuse2 either. With zsyncmake on the host (CI installs the zsync
  # package) appimagetool also writes the .zsync, into its working directory, hence the cd.
  (cd "$DIST" && ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream \
    --runtime-file "$RUNTIME" -u "$UPDATE_INFO" "$APPDIR" "$OUT")
  echo "wrote $OUT"
  if [ -s "$OUT.zsync" ]; then
    echo "wrote $OUT.zsync"
  else
    warn "zsyncmake not found, so $OUT.zsync was not written; AppImage delta updates need it"
  fi
fi

if [ -z "${CROSS_TARGET:-}" ]; then
  "$STAGE/usr/bin/quatrelle-cli" --version
elif [ -n "${EMULATOR:-}" ]; then
  "$EMULATOR" "$STAGE/usr/bin/quatrelle-cli" --version
fi
echo "==> done"
ls -lh "$DIST"
