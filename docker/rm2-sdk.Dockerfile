# Cross-compilation environment for reMarkable 2, using the official
# reMarkable SDK (Yocto "codex" toolchain).
#
# Build context must contain the SDK installer named by SDK_INSTALLER
# (scripts/build-rm2.sh downloads it into .cache/sdk/ and uses that dir).
#
# On Apple Silicon use the aarch64-host SDK with --platform linux/arm64;
# on x86_64 hosts use the x86_64-host SDK with --platform linux/amd64.
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      python3 xz-utils zstd file ca-certificates make \
 && rm -rf /var/lib/apt/lists/*

ARG SDK_INSTALLER
COPY ${SDK_INSTALLER} /tmp/sdk-installer.sh
RUN chmod +x /tmp/sdk-installer.sh \
 && /tmp/sdk-installer.sh -y -d /opt/rm2-sdk \
 && rm /tmp/sdk-installer.sh

# Login shells get the cross environment (CC, CXX, CMake toolchain, sysroot).
RUN echo '. /opt/rm2-sdk/environment-setup-cortexa7hf-neon-remarkable-linux-gnueabi' > /etc/profile.d/rm2-sdk.sh

WORKDIR /src
ENTRYPOINT ["/bin/bash", "-lc"]
CMD ["bash"]
