FROM debian:trixie
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
    ibus-typing-booster ibus python3-gi gir1.2-ibus-1.0 python3 python3-dbus python3-pip \
    hunspell-en-us hunspell-es hunspell-de-de hunspell-fr hunspell-pt-pt hunspell-pt-br hunspell-it hunspell-el hunspell-pl hunspell-tr \
    presage libpresage1v5 libpresage-data libpresage-dev \
    locales ca-certificates xvfb dbus-x11 >/tmp/apt.log 2>&1 || (tail -30 /tmp/apt.log; exit 1)
RUN dpkg -l ibus-typing-booster presage libpresage1v5 libpresage-data ibus python3-gi 'hunspell-*' | grep ^ii | awk '{print $2, $3}' > /opt/versions.txt
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends g++ >/tmp/apt2.log 2>&1 || (tail -20 /tmp/apt2.log; exit 1)
