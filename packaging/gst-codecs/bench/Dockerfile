# The bench on a Linux host with an NVIDIA GPU: SteamOS 3.9's GStreamer with
# its own (unpatched) libgstcodecs, plus the nvcodec plugin, which SteamOS
# does not ship, built from the same gst-plugins-bad release.
FROM playwake-gst-codecs
RUN pacman -S --noconfirm --needed gst-plugins-bad-libs python-gobject ffmpeg \
    && pacman -Scc --noconfirm
ADD --checksum=sha256:d8af55faef2958c1a8663751475ee46f5164877cf4d8c5913ea906ef180aeb71 \
    https://gstreamer.freedesktop.org/src/gst-plugins-bad/gst-plugins-bad-1.28.5.tar.xz /tmp/
RUN cd /tmp && tar -xf gst-plugins-bad-1.28.5.tar.xz && cd gst-plugins-bad-1.28.5 \
    && meson setup _build --prefix=/opt/nvcodec --buildtype=release -Dauto_features=disabled \
        -Dnvcodec=enabled -Dtests=disabled -Dexamples=disabled -Dintrospection=disabled -Dnls=disabled \
    && meson install -C _build >/dev/null \
    && find /opt/nvcodec/lib -maxdepth 1 -name 'libgst*' ! -name 'libgstcuda*' -delete \
    && cd /tmp && rm -r gst-plugins-bad-1.28.5 gst-plugins-bad-1.28.5.tar.xz
# Only libgstcuda stays next to the plugin; every other library comes from SteamOS.
ENV GST_PLUGIN_PATH=/opt/nvcodec/lib/gstreamer-1.0
