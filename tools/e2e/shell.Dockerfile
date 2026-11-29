# The image the desktop app's shell is built and run in on Linux (docs/e2e-shell): Ubuntu 24.04 with what Tauri needs to build (WebKitGTK 4.1
# headers) and what a window needs to run (Xvfb, a session bus, fonts, IBus). The Rust toolchain and the cargo cache come from the host
# (mounted), so the image has none.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential pkg-config ca-certificates curl file \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      xvfb xauth x11-utils imagemagick dbus dbus-x11 libgl1-mesa-dri \
      ibus ibus-gtk3 fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji fonts-dejavu-core \
      rpm dpkg-dev \
    && rm -rf /var/lib/apt/lists/*
RUN apt-get update && apt-get install -y --no-install-recommends xdotool x11-xserver-utils webkit2gtk-driver && rm -rf /var/lib/apt/lists/*
# For tools/e2e/update.sh, which samples the app's sockets with `ss`.
RUN apt-get update && apt-get install -y --no-install-recommends iproute2 && rm -rf /var/lib/apt/lists/*
