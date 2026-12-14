# Brunch Era

Obchod s rozvozem svačin. Frontend používá Rust, Leptos CSR a Trunk. Backend je Rust/Axum s PostgreSQL. Obchod a administraci obsluhuje stejný server, takže nejsou potřeba oddělené domény ani CORS.

## Objednávka a účet

- Dynamický katalog s kompaktními produktovými kartami a kategoriemi. Karty ukazují první větu popisu, nejvýše 120 znaků. Pokud popis pokračuje, ukázka vždy končí třemi tečkami. Detail zobrazuje celý popis výchozí rozbalený, varianty a alergeny, celé složení lze rozbalit. Košík zůstává zachovaný po obnovení stránky. Při první návštěvě si zákazník v liště **Souhlas s cookies** zvolí **Povolit** nebo **Odmítnout**. Po povolení si prohlížeč pamatuje zboží a varianty až sedm dní. Po odmítnutí zůstane košík dostupný v otevřené kartě.
- Nabídka zboží a přidávání do košíku jsou dostupné i bez PSČ. Povolené PSČ je nutné až pro dokončení objednávky.
- Nákup bez přihlášení a bez samostatného registračního formuláře. Povinné jsou jméno příjemce, telefon, e-mail a doručovací adresa. Návrhy adres z RÚIAN doplní ulici, město a PSČ. Všechna pole lze vyplnit i ručně. Firma a pokyny pro kurýra jsou volitelné.
- V administraci v části **Doprava a nastavení** lze pro rozvoz i osobní odběr nastavit předstih v kalendářních dnech a čas uzávěrky v Praze. Výchozí předstih je 1 den a uzávěrka ve 20:00. Při nastavení 2 dnů a 09:00 se středeční termín uzavře v pondělí přesně v 09:00. Kalendář nabízí pouze pracovní dny mimo české svátky. V administraci lze nastavit výchozí časová okna rozvozu a přepsat je u jednotlivých PSČ.
- V části **Doprava a nastavení → Blokované termíny** vyberte jeden den nebo rozsah od/do. Potvrzením se zruší otevřené objednávky rozvozu i osobního odběru v celém rozsahu. U každého dne je seznam zrušených objednávek s odkazem na detail. Zaplacená objednávka je označená k vrácení peněz. Tlačítko **Uvolnit den** zpřístupní termín novým objednávkám. Dříve zrušené objednávky zůstanou zrušené.
- Obchod nabízí platbu kartou nebo hotově při převzetí a online platbu přes Teya. Zákazník při objednání uvidí povolené způsoby platby.
- Server vždy spočítá cenu z databáze. Změnu ceny nebo dopravy mezi výběrem a odesláním musí zákazník znovu potvrdit.
- Objednávka, její položky, odečet skladu a e-mailová fronta se uloží jednou transakcí. Opakovaný požadavek se stejným klíčem nevytvoří další objednávku.
- Účet bez hesla vzniká automaticky s první úspěšně uloženou objednávkou nebo při prvním přihlášení. Přihlášení vyžaduje jednorázový odkaz z e-mailu s platností 15 minut a potvrzení kliknutím. Samotná objednávka zákazníka nepřihlásí.
- Objednávky se automaticky přiřazují k účtu podle normalizovaného e-mailu, včetně dřívějších nákupů bez přihlášení. Po ověření e-mailu zákazník vidí jejich historii a může zopakovat nákup za aktuální ceny. Nákup na jiný e-mail patří účtu této adresy.
- Potvrzení pro obchod i zákazníka a e-maily při změně stavu objednávky.

## Administrace

Na `/admin/` se správce přihlásí e-mailem a heslem. Účty a oprávnění jsou pouze v databázi, start aplikace je nepřepisuje podle konfigurace. Hesla se ukládají pomocí Argon2id s vlastním náhodným saltem pro každé heslo. Zákaznický e-mailový odkaz nikdy nepřihlásí správce do administrace.

Sekce **Administrátoři** umožňuje přidat správce podle e-mailu a hesla, nastavit nové heslo a odebrat oprávnění. Posledního správce nelze odebrat ani při souběžných požadavcích. Změna hesla nebo odebrání oprávnění okamžitě ukončí jeho relace. Zákaznický účet a objednávky se nemažou. Novému správci předejte přístupové údaje bezpečně, aplikace hesla neposílá e-mailem.

- **Zboží a ceny** umožňuje správu nabídky, skladu, složení, alergenů i archivaci. Minimální odběr je 0 až 99 kusů. Při hodnotě 0 přidá zákazník první kus, při vyšším minimu rovnou nastavené množství. Prázdná hodnota skladu znamená neomezenou dostupnost.
- V administraci otevřete **Zboží a ceny → Pořadí zboží**. Přetažením karty v mřížce nebo pomocí šipek změníte pořadí nabídky. Změna se uloží hned. Pozice začínají nulou vlevo nahoře. Nové a znovu aktivované zboží se přidá na konec, po odebrání položky se zbývající pozice posunou.
- V editoru zboží lze vybrat více fotografií najednou, přetáhnout je do požadovaného pořadí nebo je odebrat. Změny se zveřejní po uložení zboží. První fotografie je titulní v nabídce a košíku. V detailu zákazník vybírá mezi snímky pomocí náhledů.
- Produktové i hlavní fotografie lze nahrát ve formátu JPEG, PNG nebo WebP do 80 MiB. Server upraví orientaci a při zachování poměru stran zmenší snímek na nejvýše 1 440 px na delší straně. Neprůhledné fotografie uloží jako JPEG v kvalitě 88, průhledné jako PNG. Změny cen mají historii. Starší objednávky si uchovají původní název, cenu a dopravu.
- V sekci **Kategorie** lze založit nebo přejmenovat kategorii i odstranit kategorii se zbožím. Přejmenování se promítne do přiřazených položek. Po odstranění zůstanou všechny položky v katalogu bez kategorie.
- V sekci **Objednávky** lze vyhledávat a filtrovat, zobrazit kontakt a doručení, evidovat úhradu a měnit stav. Zaškrtnutím více objednávek ve stejném stavu je přesunete společně. Při hromadném dokončení dobírek potvrďte převzetí plateb. Pokud některou z vybraných objednávek mezitím někdo změnil, obnovte výběr.
- Před vystavením první faktury vyplňte sekci **Fakturační údaje**. V detailu objednávky doplňte odběratele, datum plnění a splatnost. Plátce DPH zadá sazbu u každé položky a účtované dopravy. Vystavenou fakturu s vlastním číslem můžete kdykoli znovu otevřít, vytisknout nebo uložit jako PDF přes tiskový dialog.
- V sekci **Doprava a nastavení** nastavíte cenu dopravy, hranici dopravy zdarma, příjemce objednávek a výchozí časová okna. V **Oblastech rozvozu** lze obsluhovaná PSČ přidávat, měnit a vypínat. U jednotlivého PSČ můžete výchozí okna nahradit vlastními. Mezery v PSČ se ignorují.
- V **Doprava a nastavení** můžete samostatně vypnout osobní odběr, platbu kartou při převzetí a platbu hotově při převzetí. Obě platby při převzetí platí pro rozvoz i odběr. Pro prodej pouze s online platbou nejprve zapněte produkční bránu v **Platby Teya** a poté vypněte obě platby při převzetí.
- V **Obecné nastavení webu → Google Analytics a Správce značek** vložte ID pro přímé GA4 (`G-…`) nebo webový kontejner Google Tag Manageru (`GTM-…`) a klikněte na **Uložit a zveřejnit**. Prázdné pole měření vypíná. [Nastavení měření návštěvnosti a nákupů](#měření-návštěvnosti-a-nákupů)
- V přímém režimu se knihovna GA4 načítá v hlavičce veřejných stránek i před volbou cookies. Kontejner GTM se načte až po souhlasu. Pro kontrolu měření otevřete obchod, v nastavení cookies zvolte **Povolit** a v GA4 otevřete **Přehledy → V reálném čase**.
- **Zákazníci** zobrazí účty a počty všech objednávek přiřazených podle e-mailu. Existence účtu sama nepotvrzuje ověření adresy. V sekci **E-maily** můžete listovat historií po 25 zprávách. Tlačítkem **Minulý měsíc** přejdete na předchozí kalendářní měsíc. V poli **Měsíc vytvoření** můžete vybrat i starší období. Tlačítko **Napsat hromadný e-mail** zobrazí počet různých adres z objednávek včetně nákupů bez přihlášení. Rozeslání potvrďte po vyplnění předmětu a textu. Každému příjemci přijde samostatná zpráva.

Pro ranní kontrolu otevřete **Objednávky** a zvolte **Dnes**, případně **Zítra** nebo konkrétní **Den doručení**. Filtr vybírá požadovaný den doručení bez ohledu na datum vytvoření objednávky. Lze ho kombinovat se stavem a hledáním, platí i při stránkování. **Všechny dny** zruší pouze omezení na den. Rychlé volby se řídí časovým pásmem Europe/Prague. Pro kontrolu objednávek určených k přípravě sledujte jejich stav, zejména nevyřizujte objednávky čekající na online platbu, zrušené nebo vypršelé.

V **E-maily → Nastavení SMTP** zadejte odchozí server poskytovatele, port, uživatelské jméno a heslo ke schránce. U WEDOSu najdete server v detailu hostingu v části **Adresy služeb**. Zvolte **587 · STARTTLS** a jako jméno zadejte celou adresu schránky. **Ověřit připojení** zkontroluje šifrované spojení a přihlášení bez odesílání zprávy. **Ověřit a uložit** zopakuje kontrolu a po úspěchu přepne odesílání na nový účet.

V **E-maily → Změnit odesílatele** nastavíte adresu a volitelné jméno, které příjemci uvidí v poli **Od**. Zadejte adresu, ze které váš poskytovatel SMTP povoluje odesílat. Změna platí i pro zprávy čekající ve frontě, včetně potvrzení objednávek a přihlašovacích odkazů.

Příjemce objednávek nastavíte v **Doprava a nastavení**. **Hlavní e-mail pro příjem objednávek** dostává oznámení a slouží jako kontakt v potvrzení pro zákazníka. Do pole **Další příjemci objednávek** lze přidat další adresy, každou na samostatný řádek nebo oddělenou čárkou či středníkem. Celkem lze nastavit až 20 různých příjemců. Každý dostane samostatnou zprávu, duplicitní adresy se neopakují a další adresy se zákazníkům nezobrazují. Změna se použije po uložení bez restartu serveru, již zařazené zprávy zůstávají původním příjemcům.

U platby při doručení oznámení vznikne hned po přijetí objednávky, u online platby až po ověřené úhradě. Všichni nastavení příjemci dostávají také upozornění na pozdní platbu uzavřené objednávky. Zákazník dostává vlastní potvrzení, před online úhradou nejprve zprávu o čekání na platbu. E-maily obsahují den a časové okno doručení, položky, množství, ceny, způsob platby, adresu a kontakty. Objednávky zůstávají dostupné v administraci i při potížích s doručením zprávy.

Platba při doručení přejde rovnou do stavu „Přijata“. Online objednávka nejprve čeká na zaplacení a přijme se až po ověření úhrady u Teya. Dále stavy postupují `přijata → potvrzena → na cestě → doručena`. Před doručením lze nezaplacenou objednávku zrušit, čímž se rezervované kusy jednou vrátí. Platbu při doručení lze zaznamenat na cestě nebo při doručení. Online platbu ověřuje server, ručně ji označit za přijatou nelze. Nezaplacenou online objednávku lze stornovat až po ověření konečného neúspěchu nebo expirace relace u Teya. Doručená objednávka musí být zaplacená. Po vrácení celé platby zvolte v detailu objednávky **Označit jako refundováno**. Pokud potřebujete před doručením zrušit i samotnou objednávku, po zaevidování refundace ji samostatně stornujte.

## Měření návštěvnosti a nákupů

Přímé GA4 začne po zadání ID a souhlasu návštěvníka měřit zobrazení veřejných stránek a nákupy. Při přechodu na GTM nejprve připravte a publikujte webový kontejner podle následujících kroků. Až poté v administraci obchodu zaměňte `G-…` za `GTM-…`. Použijete-li v kontejneru původní ID měření GA4, nákupy i návštěvnost navážou na dosavadní přehledy.

1. V GTM přidejte **značku Google** s vaším `G-…`. Použijte spouštěč typu **Vlastní událost** s názvem `brunch_analytics_ready`, vyžadujte souhlas `analytics_storage` a nastavte parametr `send_page_view` na `false`. Web načte kontejner po souhlasu a tuto událost vyšle, jakmile se kontejner načte a souhlas stále platí. V datovém streamu GA4 vypněte rozšířené měření, aby kliknutí, formuláře a historie prohlížeče nespouštěly další měření.
2. Přidejte dva spouštěče typu **Vlastní událost** s přesnými názvy `brunch_page_view` a `purchase`. Pro každý vytvořte značku **Google Analytics: událost GA4** se stejným `G-…`. První značce nastavte název odesílané události `page_view`, druhé `purchase`. Pro obě vyžadujte souhlas `analytics_storage`.
3. V obou značkách namapujte parametry `page_location`, `page_title` a `page_referrer` na stejnojmenné proměnné datové vrstvy. Pro `page_view` přidejte i `campaign_source`, `campaign_medium` a `campaign_name`. Web předává očištěné hodnoty a u nákupu používá veřejnou adresu obchodu. U značky `purchase` také zapněte **Odesílat data elektronického obchodu** a jako zdroj vyberte **Datová vrstva**. [Měření elektronického obchodu přes GTM](https://developers.google.com/analytics/devguides/collection/ga4/ecommerce?client_type=gtm)
4. Po zapnutí ověřte v testovacím streamu GA4 jedno zobrazení při otevření produktu a jeden nákup při přijetí objednávky. Odmítnutí nebo odvolání souhlasu v **Nastavení cookies** zastaví další měření. [Ověření pomocí Tag Assistant](https://developers.google.com/tag-platform/security/guides/consent-debugging)

U hotovosti a karty při převzetí vzniká `purchase` přijetím objednávky serverem. U online platby až po ověření skutečné produkční platby v objednávkovém procesu. Testovací, neúspěšné platby a platby čekající na kontrolu obsluhou se nepočítají. Měření probíhá v prohlížeči. Pokud zákazník po platbě zavře bránu a do obchodu se nevrátí, objednávka může v GA4 chybět.

Událost obsahuje číslo objednávky v `transaction_id`, měnu `CZK`, objednané produkty, množství a jednotkové ceny. Hodnota `value` odpovídá mezisoučtu zboží v Kč podle přijaté objednávky, dopravu uvádí samostatné pole `shipping`. Objednávka obsahuje konečné ceny včetně případné DPH, samostatný rozpis DPH vzniká až při fakturaci. Zákaznické a platební údaje do události nevstupují.

## Místní spuštění

Potřebujete Rust podle `rust-toolchain.toml`, Trunk 0.21.14 a PostgreSQL 18. Pro nahrávání fotografií a testy jejich zpracování potřebuje backend také nástroje libvips v `PATH` (na Debianu a Ubuntu balíček `libvips-tools`). Pro místní databázi a zachytávání e-mailů je připraven Docker Compose:

```bash
cp .env.example .env
docker compose up -d
./scripts/dev.sh
```

Obchod a administrace běží na `http://127.0.0.1:3100`, místní e-mailová schránka na `http://127.0.0.1:18026`. Všechny zprávy z výchozího místního nastavení zůstávají v Mailpitu, objednávky chodí na `orders@example.test`. Správce se automaticky nezakládá.

Při prvním spuštění se automaticky provedou migrace a ve vývojovém režimu vloží původních šest ukázkových produktů. Prvního správce vytvořte jednorázovým příkazem do databáze. Heslo zadáváte skrytě a předává se standardním vstupem, ne argumentem ani proměnnou prostředí:

```bash
python3 -c 'import getpass,sys; sys.stdout.write(getpass.getpass("Heslo prvního správce: "))' | cargo run --locked --manifest-path server/Cargo.toml -- --initialize-admin admin@example.test
```

Příkaz odmítne založení, pokud už existuje správce. Další účty se spravují v administraci. Výchozí doprava stojí 49 Kč, od 350 Kč je zdarma. Existující data se při dalších startech nepřepisují. Ukázkové zboží, složení a fotografie je před skutečným prodejem potřeba upravit v administraci.

Před první objednávkou nastavte v administraci v sekci **Oblasti rozvozu** skutečně obsluhovaná PSČ. Migrace žádná PSČ nepovoluje automaticky. Prázdný seznam nebo seznam bez aktivních PSČ znamená, že nové objednávky nelze přijmout. Zákazník uvidí dostupnost při zadávání adresy a server ji znovu ověří při odeslání. Změna oblastí neovlivní dříve přijaté objednávky ani jejich bezpečné opakování při ztrátě odpovědi.

Pro nativní PostgreSQL nastavte `DATABASE_URL`, pro vlastní místní SMTP odpovídající proměnné. Backend čte `.env` v kořeni projektu. `./scripts/dev.sh` sestaví frontend a spustí backend. Po změně frontendu skript znovu spusťte. Statický výstup musí být pro tento backend sestaven s cestou `/`.

```bash
./scripts/build.sh --public-url /
cargo run --locked --manifest-path server/Cargo.toml
```

Skripty hledají Trunk v `PATH`, `target/tools/trunk/trunk` nebo v sousedním `obecni-web/target/tools/trunk/trunk`. Lze nastavit `BRUNCH_TRUNK_BIN`. Sousední projekt není závislost aplikace. Sestavení přesune zaváděcí JavaScript do samostatného souboru, aby bylo kompatibilní s bezpečnostní politikou serveru.

`docker compose down` zastaví místní služby a zachová databázový svazek. Přepínač `-v` by databázi smazal.

## Dohledatelnost ve vyhledávačích

Úvodní stránka a veřejné detaily `/?product=ID` vracejí aktuální nabídku přímo v HTML, včetně názvů, cen a odkazů. Detail obsahuje celý popis, složení a alergeny. Interaktivní obchod tento obsah nahradí až po načtení dat. Při vypnutém JavaScriptu nebo chybě aplikace zůstává nabídka čitelná, objednání vyžaduje JavaScript.

`/sitemap.xml` se generuje z aktivních produktů v databázi a `/robots.txt` na ni odkazuje. Kanonické adresy vycházejí z `PUBLIC_URL`, nikoli z hlavičky návštěvníka. Neexistující, archivované a neplatné produktové odkazy vracejí 404. Administrace, zákaznický účet, společný košík a technický `/index.html` mají `noindex`. Samotné zpřístupnění obsahu nezaručuje indexaci. Stav konkrétní adresy lze ověřit v Google Search Console, kde lze také odeslat sitemapu.

## Testy

Použijte samostatnou místní databázi. Integrační testy vytvářejí a odstraňují vlastní schémata, nepřepisují aplikační tabulky.

```bash
export TEST_DATABASE_URL=postgres://brunch:brunch-local@127.0.0.1:55434/brunch
./scripts/test.sh
```

Samostatné příkazy:

```bash
cargo test --locked --lib
cargo test --locked --manifest-path server/Cargo.toml --lib
cargo test --locked --manifest-path server/Cargo.toml --test api --test mail --test security --test media --test payments -- --ignored --test-threads=1
cargo clippy --locked --manifest-path server/Cargo.toml --all-targets -- -D warnings
```

Po sestavení obchodu spustí `node scripts/test-analytics-loading-browser.cjs` testy pomalého a zablokovaného GTM v Chromiu. Pro testy se skutečným backendem nastavte `TEST_BASE_URL` na samostatný místní obchod a `TEST_ADMIN_PASSWORD` na heslo jeho testovacího správce. Následující příkazy spusťte v uvedeném pořadí.

```bash
node scripts/test-analytics-browser.cjs
node scripts/test-analytics-checkout-browser.cjs
```

Druhý test potřebuje dvě objednatelné položky, aktivní PSČ s placenou dopravou pro testovací košík a povolenou hotovost i kartu při převzetí. Vytvoří a následně stornuje zkušební objednávky. Oba testy zachycují požadavky na Google a po ověření vracejí původní ID měření.

Databázové a SMTP integrační testy jsou označeny `ignored`, protože bez PostgreSQL nemají smysluplný výsledek. Skript výše je vždy výslovně spouští a při chybě nebo chybějící databázi skončí neúspěšně. SMTP test spouští skutečný místní testovací SMTP server a ověřuje i opakování po výpadku. Scénáře a rozsah jsou v `docs/test-plan.md`, výsledky místního ověření v `docs/local-verification.md`.

## Provozní nastavení

`PUBLIC_URL` musí odpovídat adrese webu. Mimo localhost je vyžadováno HTTPS. Relace používá HttpOnly cookie, SameSite=Lax a při HTTPS také Secure. Zápisové API ověřuje původ požadavku a vlastní hlavičku. Administrátorská oprávnění se kontrolují na serveru pro každý endpoint, ne pouze zobrazením menu.

Nové objednávky ukládají IP adresu spojení. Je dostupná pouze v detailu objednávky správci, starší objednávky mají prázdnou hodnotu. Výchozí `TRUST_CADDY_CLIENT_IP=false` používá adresu TCP spojení a ignoruje hlavičky klienta. Produkční Compose zapíná tuto volbu pouze za vyhrazeným Caddy, který přepisuje `X-Brunch-Client-IP` skutečnou adresou svého TCP spojení. Aplikační port nesmí být publikován ani jinak dostupný mimo soukromou Docker síť. `X-Forwarded-For`, `Forwarded` a `X-Real-IP` se pro ukládání nepoužívají. Při prvním nasazení této změny nejprve načtěte nový Caddyfile, pak spusťte novou aplikaci. Při přidání další proxy nebo CDN je nutné znovu nastavit důvěryhodný vstup.

Obchodní podmínky jsou na `/obchodni-podminky/` a upravují se v administraci v sekci **Obchodní podmínky**. Uložení rovnou zveřejní novou verzi bez restartu. Nová objednávka vyžaduje výslovný souhlas s aktuální verzí, uchová její číslo a zákazník dostane celé přijaté znění e-mailem. Starší verze zůstávají dostupné přes `?version=N` a úprava podmínek nemění již přijaté objednávky. Výchozí text se zavádí pouze jednou, restart ani nové nasazení administrátorské změny nepřepíší.

Provozovatel zadal název Mysterium Gaudi, dočasné IČO `11111111` a pozdější doplnění sídla a kontaktů. Tyto údaje jsou v prvním oddílu transparentně označeny a je potřeba je nahradit skutečnými údaji v administraci. Právní podklady a provozní předpoklady jsou v [docs/terms-sources.md](docs/terms-sources.md).

Pro nasazení pomocí Docker Compose nastavte v `/etc/brunch/brunch.env` výchozí server `SMTP_HOST`, port `SMTP_PORT` (výchozí 587) a výchozího odesílatele `SMTP_FROM`. Pokud poskytovatel vyžaduje přihlášení, nastavte `SMTP_USERNAME` a buď `SMTP_PASSWORD`, nebo cestu `SMTP_PASSWORD_FILE`. Spojení nastavené při nasazení používá STARTTLS. Přednost má ověřený účet uložený v administraci. `ORDER_EMAIL` určuje počátečního příjemce objednávek. Tajné hodnoty patří do prostředí nebo chráněných souborů, nikdy do Git repozitáře. Administrátorské účty se v konfiguraci nenastavují. Služba potřebuje zálohovaný PostgreSQL, HTTPS reverse proxy a provozní dohled. API dostupnost ověřuje `/api/health`.

Fronta opakuje selhané odeslání s prodlužujícím se odstupem, po osmi pokusech zůstane zpráva jako selhaná v administraci. E-mail se považuje za odeslaný až po přijetí SMTP serverem, nikoli za prokazatelně doručený do schránky. Při pádu přesně mezi SMTP přijetím a uložením výsledku může přijít duplikát. Opakované odeslání má stejné Message-ID. Objednávka se při potížích s e-mailem neztratí.

Časová okna jsou požadavkem zákazníka, nikoli rezervací kapacity kurýra. Oblast rozvozu se kontroluje podle PSČ, existence konkrétní ulice nebo shoda města s PSČ se neověřuje. Tato verze nemá napojení na dopravce, GPS sledování ani automatické plánování tras. Obsluha potvrzuje přijetí a proveditelnost doručení v administraci. Veřejné spuštění vyžaduje doplnění skutečných kontaktních a obchodních údajů provozovatele, podmínek a pravidel zpracování zákaznických údajů.

## Nasazení na Zoner Cloud

Pro samostatný VPS je připravené produkční nasazení přes Docker Compose s PostgreSQL a Caddy pro automatické HTTPS. Hotový aplikační obraz se sestavuje mimo VPS pomocí `./scripts/package-release.sh`. Doména a SMTP se nastavují v chráněné konfiguraci na VPS. Online platby nastavuje správce obchodu v sekci **Platby Teya**. Účty správců a provozní nastavení obchodu jsou v databázi. Staging a produkce automaticky nezakládají ukázkové zboží. Přípravu serveru, všechny potřebné údaje, kontroly, zálohy, zkoušku obnovy a aktualizaci popisuje [docs/zoner-cloud.md](docs/zoner-cloud.md). GitHub Pages neumí spustit tento backend ani PostgreSQL.

## Teya a obnova plateb

Zadání přístupových údajů v administraci, registraci webhooku a chování při restartu popisuje [docs/teya-payments.md](docs/teya-payments.md). Platební úloha se ukládá s objednávkou do PostgreSQL. Po restartu pokračuje se stejným identifikátorem. Přijetí platby vyžaduje ověření u Teya, návrat zákazníka z brány nestačí. Nezaplacená online objednávka po 60 minutách automaticky vyprší a vrátí rezervované zboží. Lhůtu lze nastavit proměnnou `ONLINE_PAYMENT_TIMEOUT_MINUTES` (1 až 1440), uložený termín se restartem nemění. Údržba termíny kontroluje každou sekundu i při výpadku Teya. Známé platby server sám pravidelně ověřuje, pozdní úhradu eviduje k dořešení obsluhou. Online platby zůstávají bez konfigurace vypnuté. Místní simulované testy nenahrazují ověření se skutečným staging účtem Teya před spuštěním.

## Struktura

- `src/`, `style/`: zákaznický obchod a objednávka
- `public/admin/`: administrace
- `server/src/`: autentizace, obchodní API, e-mailová fronta
- `server/migrations/`: verzované PostgreSQL migrace
- `server/tests/`: skutečné HTTP, databázové a SMTP testy
- `docs/api-contract.md`: datové rozhraní
- `compose.yaml`, `.env.example`: místní služby a konfigurace
