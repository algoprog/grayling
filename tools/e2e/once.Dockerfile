# The image for tools/e2e/once-ibus.sh (one suggestion in a box, with a real browser and a real IBus), for a computer that has neither: Ubuntu
# 24.04 (IBus 1.5.29, as tools/e2e/ibus.sh uses), Xvfb, a small window manager (openbox), xdotool, a session bus, and Firefox from Mozilla's own apt repository (the one of
# Ubuntu is a snap, which does not run in a container). The Rust toolchain, the cargo cache and node 22 come from the host (mounted).
#
#   docker build -t gray-once -f tools/e2e/once.Dockerfile tools/e2e
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget gnupg \
      ibus ibus-gtk3 libgtk-3-0t64 xvfb xauth xdotool x11-utils x11-xkb-utils xkb-data dbus dbus-x11 libglib2.0-bin \
      openbox fonts-dejavu-core fonts-noto-core adwaita-icon-theme libgl1-mesa-dri procps \
    && install -d -m 0755 /etc/apt/keyrings \
    && wget -q https://packages.mozilla.org/apt/repo-signing-key.gpg -O /etc/apt/keyrings/packages.mozilla.org.asc \
    && echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" > /etc/apt/sources.list.d/mozilla.list \
    && printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla \
    && apt-get update && apt-get install -y --no-install-recommends firefox \
    && rm -rf /var/lib/apt/lists/*
# A new profile asks for the terms of use before any page: the policy that says they were accepted, and no first-run page.
RUN install -d /usr/lib/firefox/distribution \
    && printf '%s\n' '{"policies":{"SkipTermsOfUse":true,"DontCheckDefaultBrowser":true,"OverrideFirstRunPage":"","OverridePostUpdatePage":"","DisableTelemetry":true,"DisableFirefoxStudies":true,"NoDefaultBookmarks":true,"DisableAppUpdate":true,"Preferences":{"browser.aboutwelcome.enabled":{"Value":false,"Status":"locked"}}}}' > /usr/lib/firefox/distribution/policies.json
# For the pictures of the run (xwd) and nothing else.
RUN apt-get update && apt-get install -y --no-install-recommends x11-apps && rm -rf /var/lib/apt/lists/*
