# Nasazení na NAS

Dva kontejnery z hotových obrazů na ghcr.io (amd64 i arm64):

| Kontejner | Obraz | Co dělá |
|---|---|---|
| `garmin-connect` | `ghcr.io/tomaszmek/peaka-garmin` | Garmin most: jediné přihlášení ke Garminu, používá ho Peaka i n8n |
| `peaka` | `ghcr.io/tomaszmek/peaka-core` | web, úložiště a moduly, port 8080 |

Soubory: `docker-compose.yml` (neměnit) a `.env.example` (vzor nastavení).

## Přechod z runlab na Peaka (v0.17.0, #211)

Projekt se přejmenoval. Data, Garmin most a n8n zůstávají, přihlášení i nastavení v prohlížeči platí dál.

1. Ve stacku vyměň obsah `docker-compose.yml` za nový (obrazy `peaka-core` a `peaka-garmin`, kontejner `peaka`).
2. Proměnné můžeš nechat: `RUNLAB_VERSION`, `RUNLAB_DATA_DIR` a `RUNLAB_PORT` fungují dál. Nové názvy
   `PEAKA_*` mají přednost; verzi nastav na `v0.17.0` nebo novější.
3. Nasaď znovu. Pokud stack spouštíš z příkazové řádky, nejdřív zastav starý (`docker compose -p runlab down`),
   jinak se nový nespustí kvůli obsazenému jménu `garmin-connect`. Složka s daty zůstává stejná.
4. Příkazy v terminálu kontejneru jsou `peaka admin …` (starý `runlab admin …` funguje dál).

Staré obrazy `runlab-core` a `runlab-garmin` na ghcr.io zůstanou, jen se už nebudou aktualizovat.

## Předpoklady

- Docker s Compose v2 (Synology Container Manager, Dockhand, Portainer…).
- Síť `garmin-bridge` sdílená s n8n. Když neexistuje: `docker network create garmin-bridge`
  (v Dockhandu Networks → Create) a připoj do ní i kontejner n8n.
- Složky na NASu pro token Garminu a pro data Peaky.

## Nastavení (.env / proměnné stacku)

| Proměnná | Příklad | Význam |
|---|---|---|
| `PEAKA_VERSION` | `v0.31.1` | verze obrazů; aktualizace = změnit a znovu nasadit |
| `GARMIN_API_KEY` | (tajné) | klíč mostu, aspoň 32 znaků, **stejný jako v n8n** |
| `GARMIN_TOKENS_DIR` | `/volume1/docker/garmin-connect/tokens` | složka s Garmin tokenem |
| `GARMINTOKENS` | `/data/tokens` | cesta k tokenu v kontejneru, měň jen podle starého kontejneru |
| `PEAKA_DATA_DIR` | `/volume1/docker/Peaka/data` | data Peaky (Parquet, settings.json) |
| `PEAKA_PORT` | `8080` | port webu |
| `SYNC_FROM` | `2025-01-01` | odkud stáhnout historii při první synchronizaci |
| `TZ` | `Europe/Prague` | časové pásmo |
| `GARMIN_PUSH` | `nasucho` | tréninky z plánu do hodinek: `vypnuto`, `nasucho` (jen ukáže, co by poslal), `zapisovat` |
| `GARMIN_DEVICE_ID` | (prázdné) | hodinky pro odeslání; prázdné = jediné nebo hlavní zařízení v Garminu |
| `PEAKA_SECRETS_DIR` | `/volume1/docker/peaka/secrets` | složka s tajnými soubory (klíč servisního účtu Google), v kontejneru `/secrets` jen pro čtení |
| `GOOGLE_SERVICE_ACCOUNT_FILE` | (prázdné) | klíč servisního účtu pro přímé čtení tabulky, např. `/secrets/google-sheets.json`; prázdné = tabulku posílá n8n |
| `SHEET_SPREADSHEET_ID` | (prázdné) | ID nebo adresa tabulky trenérky (jde zadat i ve webu v nastavení modulu) |
| `SHEET_RACES` | `ne` | `ano` = závody i z listu Poznámky v tabulce; jinak jen z Garmin Connect |
| `MAP_PROVIDER` | `osm` | mapy trasy: `osm`, nebo `seznam` (Mapy.com) |
| `MAPY_API_KEY` | (prázdné) | API klíč Mapy.com pro `MAP_PROVIDER=seznam` (jen v `.env`, nikam necommitovat) |
| `MAPY_MAPSET` | `outdoor` | sada Mapy.com: `outdoor`, `basic`, `winter`, `aerial` |
| `USDA_API_KEY` | (prázdné) | klíč api.data.gov pro databázi potravin USDA (zdarma na fdc.nal.usda.gov/api-key-signup; jen v `.env`, nikam necommitovat); modul zapni v Moduly |

### Přechod z n8n na odesílání z Peaky (#106)
1. Nech `GARMIN_PUSH=nasucho` a v Moduly → joby spusť „Tréninky z plánu do hodinek“. Zpráva jobu i detail
   plánu v Kalendáři ukážou, co by Peaka vytvořila nebo přepsala. Tréninky, které tam dřív poslalo n8n
   (stejný den a značka `#r` nebo text plánu), Peaka převezme, nové nevytváří.
2. Když to sedí, vypni v n8n workflow „Treninky - plan do Garmin hodinek“ (čtení tabulky zůstává).
3. Nastav `GARMIN_PUSH=zapisovat` (proměnná nebo stránka Moduly) a nasaď znovu.

Klíč nikdy nepiš do `docker-compose.yml` ani do gitu.

### Přímé čtení Google tabulky bez n8n (#250)
Peaka umí tabulku trenérky číst sama přes Google Sheets API se servisním účtem (bez přihlašování
tvým Google účtem). n8n může mezitím posílat dál, oba způsoby jdou stejným importem.
1. V [Google Cloud Console](https://console.cloud.google.com/) založ projekt, v *APIs & Services → Library*
   zapni **Google Sheets API**.
2. *IAM & Admin → Service Accounts → Create*: název třeba `peaka`, role žádná. U účtu *Keys → Add key →
   JSON* stáhni klíč.
3. Klíč ulož na NAS do `PEAKA_SECRETS_DIR` (např. `/volume1/docker/peaka/secrets/google-sheets.json`,
   práva jen pro tebe) a v `.env` nastav `GOOGLE_SERVICE_ACCOUNT_FILE=/secrets/google-sheets.json`.
   Klíč nikdy nedávej do gitu ani do složky s daty.
4. Nasaď znovu. Na stránce **Tabulka** se ukáže e-mail servisního účtu (`…@….iam.gserviceaccount.com`):
   požádej trenérku, ať s ním tabulku nasdílí **jen pro čtení**.
5. Adresu tabulky dej do `SHEET_SPREADSHEET_ID` nebo do Nastavení → Moduly → Tabulka trenérky.
   Pak tlačítko **Načíst teď**; dál se tabulka načítá každou hodinu.
6. Až to sedí, můžeš v n8n vypnout workflow, které tabulku posílá do Peaky. Do té doby se n8n nic nemění.

Peaka stahuje jen listy, které zná (Tréninkový plán RRRR, Dotazník, Poznámky, Platby); `Info`, `VÝŽIVA`
a další listy se nenačítají vůbec.

## Náhrada stávajícího garmin-connect (#27)

Starý kontejner nemažeme, jen odstavíme, ať jde kdykoli vrátit.

1. **Opiš nastavení starého kontejneru** (Dockhand → garmin-connect → detail):
   - proměnnou `GARMIN_API_KEY` → do `GARMIN_API_KEY`,
   - svazek s tokenem: cestu na NASu → `GARMIN_TOKENS_DIR`;
     má-li proměnnou `GARMINTOKENS`, převezmi ji tak, aby ležela pod `/data/tokens`
     (např. starý svazek `…/tokens:/root/.garminconnect` a `GARMINTOKENS=/root/.garminconnect`
     → `GARMIN_TOKENS_DIR=…/tokens`, `GARMINTOKENS=/data/tokens`),
   - sítě, ve kterých je (musí v nich být i nový; `garmin-bridge` už compose řeší).
2. **Starý kontejner zastav a přejmenuj** na `garmin-connect-old` (jméno `garmin-connect` se uvolní).
3. **Nový stack**: v Dockhandu Stacks → Create, vlož obsah `docker-compose.yml`, proměnné
   z `.env.example` vyplň v nastavení stacku, Deploy. Z příkazové řádky:
   `cp .env.example .env`, upravit, `docker compose up -d`.
4. **Kontrola mostu**: v logu `garmin-connect` je `Garmin bridge pripraven na portu 8000`,
   stav kontejneru `healthy`.
5. **Kontrola n8n**: workflow „plan do Garmin hodinek“ spusť ručně s `dryRun: true`
   v uzlu Nastaveni (čte Garmin, nic nezapíše).
6. **Kontrola Peaky**: `http://<nas>:8080`, stránka Joby: první synchronizace aktivit a zdraví
   proběhne do minuty po startu. Od verze v0.2.0 web nejdřív chce vytvořit správce (viz Přihlášení).

**Návrat zpět**: stack zastav, `garmin-connect-old` přejmenuj zpět na `garmin-connect` a spusť.
Až nový most pár dní běží bez problémů, starý kontejner smaž.

## Úplně nová instalace (bez starého mostu)

Po prvním spuštění se jednorázově přihlas ke Garminu (uloží se jen token, heslo ne):
terminál do kontejneru `garmin-connect` (v Dockhandu Containers → garmin-connect → Terminal) a

```
/runtime/venv/bin/python /app/login.py
```

pak kontejner restartuj.

## Další sportovec s vlastním účtem Garmin (#178)

Každý účet Garmin má vlastní most (jeden kontejner = jedno přihlášení). Stávající `garmin-connect`
a n8n zůstávají beze změny, nový most se jen přidá.

1. **Sportovec v aplikaci Peaka**: správce na stránce Uživatelé založí účet a u „Data sportovce“ zvolí
   „nový sportovec“ (prázdná data v `data/athletes/<číslo>/`).
2. **Druhý most**: do `docker-compose.yml` přidej službu (jméno, klíč i složka s tokenem vlastní):

   ```yaml
     garmin-connect-2:
       image: ghcr.io/tomaszmek/peaka-garmin:${PEAKA_VERSION:-v0.31.1}
       container_name: garmin-connect-2
       restart: unless-stopped
       environment:
         GARMIN_API_KEY: ${GARMIN_API_KEY_2:?nastav GARMIN_API_KEY_2}
         GARMINTOKENS: /data/tokens
         TZ: ${TZ:-Europe/Prague}
       volumes:
         - ${GARMIN_TOKENS_DIR_2:?nastav GARMIN_TOKENS_DIR_2}:/data/tokens
       networks: [Peaka]
       security_opt: [no-new-privileges:true]
       logging: *logs
   ```

   Do `.env` doplň `GARMIN_API_KEY_2` (nový náhodný klíč, aspoň 32 znaků, např. `openssl rand -hex 24`)
   a `GARMIN_TOKENS_DIR_2` (prázdná složka na NASu). Klíč neposílej do `peaka`, ten ho dostane ve webu.
3. **Přihlášení ke Garminu**: jednorázově v terminálu kontejneru `garmin-connect-2`
   `/runtime/venv/bin/python /app/login.py` (přihlašuje se sám sportovec, heslo se neukládá), pak restart kontejneru.
4. **Propojení**: sportovec se přihlásí do Peaky, na stránce Moduly u Garmin most vyplní adresu
   `http://garmin-connect-2:8000` a API klíč mostu (`GARMIN_API_KEY_2`) a uloží; modul se tím rozběhne.
   Klíč se uloží jen do dat sportovce (`module-secrets/secrets.json`, práva 0600), web ukazuje jen jeho konec.

Proměnné prostředí služby `peaka` (`GARMIN_URL`, `GARMIN_API_KEY`, mapy…) platí jen pro sportovce 1.

## Aktualizace

V `.env` (proměnných stacku) změň `PEAKA_VERSION` na nové vydání a stack znovu nasaď
(`docker compose pull && docker compose up -d`). Data zůstávají ve svazcích, případné migrace
formátu proběhnou při startu a nechají zálohu `*.v0.parquet`.

## Přihlášení (od v0.2.0)

Při prvním startu Peaka vypíše do logu kontejneru `peaka` řádek
`první spuštění: … jednorázový kód: XXXXXXXXXXXX`. Otevři `http://<nas>:8080`, zadej kód a vytvoř
správce. Další účty (třeba trenérku jen pro čtení) přidáš na stránce Uživatelé.

Doporučený druhý faktor zapneš na stránce Účet (QR kód pro aplikaci v telefonu, záložní kódy si ulož).

Zapomenuté heslo: terminál do kontejneru `peaka` a `peaka admin reset-password <jméno>`.
Ztracený telefon (a žádný záložní kód): `peaka admin disable-2fa <jméno>`.

## Zabezpečení

- Do v0.2.0 Peaka nemá přihlášení. I s ním patří port 8080 jen do domácí sítě nebo VPN; HTTPS dělá
  reverzní proxy na NASu (pak se cookie posílá jen přes HTTPS).
- Instalace Peaky na plochu telefonu (PWA) a čtení bez signálu potřebují HTTPS: reverzní proxy na NASu
  (např. Synology → Login Portal → Reverse Proxy s certifikátem) nebo Tailscale (`tailscale serve`). Návod pro iOS
  a Android je v aplikaci v Nastavení → Účet.
- Widget na ploše telefonu (`GET /api/v1/widget`, token jen s oprávněním `widget:read`): Scriptable a Zkratky
  stahují z telefonu, stačí tedy VPN nebo proxy s HTTPS. U widgetů v aplikaci Claude dokumentace neříká, odkud
  stahují, a může být potřeba veřejná adresa s HTTPS. Popis je v docs/TECHNICAL.md, *Widget na ploše*.
- Most nemá publikovaný port, je dostupný jen v sítích `peaka` a `garmin-bridge`.
- Tajné hodnoty jen v `.env` / proměnných stacku.
