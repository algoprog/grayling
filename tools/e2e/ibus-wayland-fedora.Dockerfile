# The image for tools/e2e/ibus-wayland.sh on Fedora 43 (GNOME 49, IBus 1.5.3x with the prediction hint): GNOME Shell and Mutter, IBus, GNOME Text Editor, gedit, Firefox,
# Google Chrome, PyQt 6 and GTK 4 with Python bindings. The Rust program and the repository are mounted from the host (a binary built on Ubuntu runs: Fedora's glibc is newer).
#
#   docker build -t gray-ibus-wl-fedora -f tools/e2e/ibus-wayland-fedora.Dockerfile tools/e2e
FROM fedora:43
RUN dnf install -y --setopt=install_weak_deps=False \
      gnome-shell mutter gsettings-desktop-schemas ibus ibus-gtk3 ibus-gtk4 ibus-setup gnome-text-editor gedit firefox python3-gobject gtk4 gtk3 \
      python3-pyqt6 qt6-qtwayland ImageMagick dbus-daemon dbus-tools glib2 procps-ng which xorg-x11-xauth \
      google-noto-sans-fonts dejavu-sans-fonts dejavu-sans-mono-fonts adwaita-icon-theme mesa-dri-drivers mesa-libEGL curl \
    && dnf clean all
RUN curl -sSL https://dl.google.com/linux/direct/google-chrome-stable_current_x86_64.rpm -o /tmp/chrome.rpm && dnf install -y /tmp/chrome.rpm && rm /tmp/chrome.rpm && dnf clean all
# A user with id 1000, the one the script is run as (dbus-daemon wants the user in the password database).
RUN useradd -u 1000 -m ubuntu
