# SPDX-License-Identifier: MIT
# tools/image.py prepares a context from the tested standalone Linux archive.
FROM scratch
LABEL org.opencontainers.image.title="Fullbleed Print" \
      org.opencontainers.image.source="https://github.com/fullbleed-engine/fullbleed-official" \
      org.opencontainers.image.licenses="MIT"
COPY --chmod=0555 fullbleed-print /fullbleed-print
COPY LICENSE THIRD_PARTY_LICENSES.md /licenses/
COPY northstar.html ride-card.html /examples/
WORKDIR /work
USER 10001:10001
ENTRYPOINT ["/fullbleed-print"]
CMD ["-", "-"]
