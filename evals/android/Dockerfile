# Android emulator + SDK for the keyboard comparison. Build:  docker build -t gray-android evals/android
# The system image and the AVD are not baked in: setup.sh (run inside) fetches them into /work/sdk.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive ANDROID_HOME=/opt/android-sdk ANDROID_SDK_ROOT=/opt/android-sdk
RUN apt-get update && apt-get install -y --no-install-recommends \
      openjdk-17-jdk-headless unzip curl ca-certificates python3 python3-pip git \
      libpulse0 libnss3 libx11-6 libxcb1 libxkbcommon0 libgl1 libasound2t64 libdbus-1-3 \
      iproute2 procps coreutils pciutils qemu-utils cpu-checker xz-utils zip \
    && rm -rf /var/lib/apt/lists/*
ARG CMDLINE=15859902
RUN mkdir -p $ANDROID_HOME/cmdline-tools && cd /tmp \
 && curl -fsSL -o c.zip https://dl.google.com/android/repository/commandlinetools-linux-${CMDLINE}_latest.zip \
 && unzip -q c.zip -d $ANDROID_HOME/cmdline-tools && mv $ANDROID_HOME/cmdline-tools/cmdline-tools $ANDROID_HOME/cmdline-tools/latest && rm c.zip
ENV PATH=$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH
ARG GRADLE=8.14.3
RUN curl -fsSL -o /tmp/g.zip https://services.gradle.org/distributions/gradle-${GRADLE}-bin.zip && unzip -q /tmp/g.zip -d /opt && ln -s /opt/gradle-${GRADLE}/bin/gradle /usr/local/bin/gradle && rm /tmp/g.zip
RUN yes | sdkmanager --licenses >/dev/null || true
RUN sdkmanager --install "platform-tools" "emulator" >/dev/null
# FUTO draws its suggestion words without accessibility nodes: they are read from screenshots with OCR (ocr_strip.py)
RUN apt-get update && apt-get install -y --no-install-recommends tesseract-ocr tesseract-ocr-eng python3-pil python3-numpy && rm -rf /var/lib/apt/lists/*
WORKDIR /work
