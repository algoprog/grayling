# The image for tools/e2e/ibus-apps.sh: Ubuntu 24.04 (IBus 1.5.29), Xvfb, openbox, xdotool and a program of each toolkit that talks to IBus:
# GTK 3 and GTK 4 (python3-gi), Qt 5 and Qt 6 (PyQt, with their IBus plugins), Firefox (Mozilla's apt repository: Ubuntu's is a snap), Google Chrome
# (Chromium's engine; Ubuntu's chromium is a snap too), LibreOffice Writer, Mousepad (Xfce, GTK 3) and gedit. The Rust program, node and the repository are
# mounted from the host.
#
#   docker build -t gray-ibus-apps -f tools/e2e/ibus-apps.Dockerfile tools/e2e
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget gnupg \
      ibus ibus-gtk3 ibus-gtk4 libgtk-3-0t64 libgtk-4-1 gir1.2-gtk-3.0 gir1.2-gtk-4.0 python3-gi \
      python3-pyqt5 python3-pyqt6 libqt5gui5t64 libqt6gui6 qt6-qpa-plugins \
      xvfb xauth xdotool xclip x11-utils x11-xkb-utils xkb-data x11-apps dbus dbus-x11 libglib2.0-bin \
      openbox fonts-dejavu-core fonts-noto-core adwaita-icon-theme libgl1-mesa-dri procps \
      libreoffice-writer mousepad gedit \
    && install -d -m 0755 /etc/apt/keyrings \
    && wget -q https://packages.mozilla.org/apt/repo-signing-key.gpg -O /etc/apt/keyrings/packages.mozilla.org.asc \
    && echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" > /etc/apt/sources.list.d/mozilla.list \
    && printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla \
    && apt-get update && apt-get install -y --no-install-recommends firefox \
    && wget -q https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb -O /tmp/chrome.deb \
    && apt-get install -y --no-install-recommends /tmp/chrome.deb && rm /tmp/chrome.deb \
    && rm -rf /var/lib/apt/lists/*
RUN install -d /usr/lib/firefox/distribution \
    && printf '%s\n' '{"policies":{"SkipTermsOfUse":true,"DontCheckDefaultBrowser":true,"OverrideFirstRunPage":"","OverridePostUpdatePage":"","DisableTelemetry":true,"DisableFirefoxStudies":true,"NoDefaultBookmarks":true,"DisableAppUpdate":true,"Preferences":{"browser.aboutwelcome.enabled":{"Value":false,"Status":"locked"}}}}' > /usr/lib/firefox/distribution/policies.json
# LibreOffice's GTK 3 plugin (the one a GNOME desktop uses: the input method then comes through GTK); the default of the image above is the X11 one (XIM).
RUN apt-get update && apt-get install -y --no-install-recommends libreoffice-gtk3 && rm -rf /var/lib/apt/lists/*
# Electron (from npm, mounted: the binary needs these) and a headless Wayland compositor (weston) with Qt 6's and GTK 4's Wayland support.
RUN apt-get update && apt-get install -y --no-install-recommends libnss3 libasound2t64 libgbm1 libxss1 libatk-bridge2.0-0t64 libdrm2 libcups2t64 libxkbcommon0 \
      libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libpango-1.0-0 libcairo2 weston qt6-wayland libwayland-client0 wl-clipboard xclip \
    && rm -rf /var/lib/apt/lists/*
