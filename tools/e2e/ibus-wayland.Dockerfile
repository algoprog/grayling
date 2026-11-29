# The image for tools/e2e/ibus-wayland.sh on Ubuntu 24.04 (GNOME 46, IBus 1.5.29): the image of ibus-apps.Dockerfile plus GNOME Shell, Mutter and the GNOME text editor.
#
#   docker build -t gray-ibus-apps -f tools/e2e/ibus-apps.Dockerfile tools/e2e
#   docker build -t gray-ibus-wl-ubuntu -f tools/e2e/ibus-wayland.Dockerfile tools/e2e
FROM gray-ibus-apps
USER root
RUN apt-get update && apt-get install -y --no-install-recommends gnome-shell gnome-shell-common mutter gsettings-desktop-schemas gnome-session-bin \
      dconf-gsettings-backend gnome-text-editor libgtk-4-bin mesa-utils xwayland imagemagick \
    && rm -rf /var/lib/apt/lists/*
