# Obraz Peaka: jádro + moduly z Cargo workspace a webová aplikace (web/). Staví se z kořene repozitáře.

# Webová aplikace: statické soubory nezávislé na architektuře, staví se jednou na stroji buildu.
FROM --platform=$BUILDPLATFORM node:22-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
# texty ze serveru (tr! v Rustu) patří do překladů webu, kontrola je hledá ve zdrojích (#220)
COPY crates /crates
COPY modules /modules
RUN npm run check && npm run build

# Stejný Debian jako běhový obraz (bookworm): binárka nesmí chtít novější glibc, než obraz má (#168).
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY modules ./modules
# překlady přihlašovacích stránek (include_str! v crates/peaka-core/src/i18n.rs, #220)
COPY web/locale ./web/locale
RUN cargo build --release -p peaka-app

FROM debian:bookworm-slim
LABEL org.opencontainers.image.source=https://github.com/tomaszmek/peaka \
      org.opencontainers.image.description="Peaka: jádro a moduly"
# tesseract-ocr: import protokolu složení těla z obrázku (modul body, #112)
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata tesseract-ocr && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/peaka /usr/local/bin/peaka
# starý název z doby před přejmenováním (#211): `runlab admin …` i healthcheck starých compose
RUN ln -s peaka /usr/local/bin/runlab
# pojistka (#168): build selže, když binárka potřebuje novější glibc než běhový obraz
RUN need=$(grep -ao 'GLIBC_2\.[0-9]*' /usr/local/bin/peaka | sort -uV | tail -1 | cut -d_ -f2); \
    have=$(getconf GNU_LIBC_VERSION | cut -d' ' -f2); \
    [ "$(printf '%s\n%s\n' "$need" "$have" | sort -V | tail -1)" = "$have" ] || { echo "Peaka chce glibc $need, obraz má $have" >&2; exit 1; }
COPY --from=web /web/dist /usr/share/peaka/web
ENV PEAKA_DATA=/data GARMIN_URL=http://garmin-connect:8000 BIND=0.0.0.0:8080 PEAKA_WEB=/usr/share/peaka/web
EXPOSE 8080
HEALTHCHECK --interval=60s --timeout=5s --start-period=20s CMD ["peaka", "healthcheck"]
CMD ["peaka"]
