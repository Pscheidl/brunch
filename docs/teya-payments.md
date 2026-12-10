# Online platby Teya

Integrace používá Teya Hosted Checkout. Údaje karty zadává zákazník přímo na stránce Teya. Brunch Era nepřijímá ani neukládá číslo karty, CVC nebo přístupový token do prohlížeče. Cena vzniká na serveru ze skutečného katalogu, částky jsou celé haléře v CZK.

## Stavy objednávek

- `card_on_delivery` a `cash_on_delivery`: ihned `new`, v rozhraní „Přijata“, platba `unpaid` až do převzetí.
- `card`: `awaiting_payment`, v rozhraní „Čeká na zaplacení“. Sklad je rezervovaný, obchod zatím nedostává objednávku k vyřízení.
- Po ověření skutečné online úhrady před koncem lhůty: `new` a `paid`, příslušný záznam v `payment_receipts`, historie a oba potvrzovací e-maily vzniknou jednou databázovou transakcí.

Správce nemůže online objednávku ručně označit za zaplacenou ani posunout do přípravy bez ověřené úhrady. Uhrazenou objednávku nelze stornovat, automatické refundace nejsou implementované. Nezaplacenou online objednávku lze ručně stornovat až po ověření konečného `EXPIRED` nebo `COMPLETED/FAILED` u Teya. Sklad se při stornu vrátí jednou. Pouhé zavření prohlížeče ani návrat přes cancel URL takové ověření nenahrazují. Samostatná automatická expirace objednávky se řídí uloženou lhůtou níže.

## Automatická kontrola a expirace objednávek

Server sám kontroluje známé nedokončené platby přibližně každých 30 sekund, zákazník nemusí mít otevřenou stránku. Po chybě API se interval prodlužuje, úloha pokračuje po restartu. Odmítnutí a konec relace se ověřují přes API, protože Teya posílá webhook pouze k úspěchu.

Výchozí doba platnosti nezaplacené online objednávky je 60 minut. V prostředí serveru ji lze nastavit:

```dotenv
ONLINE_PAYMENT_TIMEOUT_MINUTES=60
```

Povoleny jsou celé minuty od 1 do 1440. Hodnota se počítá od vytvoření objednávky a výsledný `expires_at` se uloží do PostgreSQL ve stejné transakci. Změna konfigurace platí až pro nové objednávky. Restart ani opakované odeslání již uloženou lhůtu neprodlužují. Migrace dřívějším online objednávkám nastaví termín jednu hodinu od jejich původního vytvoření.

Samostatná údržba kontroluje termíny každou sekundu a nepotřebuje spojení s Teya. Po termínu převede dosud neověřenou online objednávku do konečného stavu `expired`, v rozhraní „Vypršela“. Vrácení skladu, historie a zpráva zákazníkovi jsou jedna transakce, opakování ani souběh nevrátí sklad dvakrát. Při vypnutém serveru nebo nedostupné databázi se údržba provede po obnovení provozu podle původního termínu. Platby při doručení a již ověřené uhrazené objednávky neexpirují.

Po termínu se zákazníkovi nevrací odkaz na platbu ani se nezakládá nová relace. Lhůta se znovu kontroluje také uvnitř transakce potvrzující platbu, takže ji nelze obejít tím, že údržba ještě neběžela. Známou relaci server může dál ověřovat kvůli pozdnímu potvrzení. Pokud se úhrada prokáže až po termínu, uchová se doklad o přijatých penězích, proces přejde do `review` s důvodem `paid_expired_order` a obsluha i zákazník dostanou upozornění. Objednávka se znovu nepřijme a uvolněný sklad se znovu nerezervuje. Refundaci nebo jinou dohodu se zákazníkem řeší obsluha.

**Lhůta objednávky je odlišná od platební relace.** Teya Hosted Checkout podle dokumentace sám expiruje po 15 minutách a publikované rozhraní nemá parametr pro změnu této doby ani příkaz k předčasnému zrušení relace. Lokální hodinová lhůta jeho relaci neprodlužuje. Již otevřenou stránku brány také nelze lokální expirací přímo zneplatnit, proto se pozdní úhrada nikdy nezahazuje. Při nejasném výsledku se automaticky nezakládá náhradní platba. [Dokumentace Teya k expiraci relace](https://docs.teya.com/online-payments/hosted-checkout/customize#session-expiry).

## Zapnutí plateb v administraci

### Údaje z portálu Teya

1. Pro test si u Teya vyžádejte testovací provozovnu se službou e-commerce. Přihlaste se pomocí svého Teya ID do [testovacího Business Portálu](https://business.teya.xyz). Pro ostrý provoz zopakujte nastavení s produkční provozovnou v [produkčním Business Portálu](https://business.teya.com). Pokud potřebujete přístup, česká podpora uvádí adresu `pomoc@teya.com`. [Pokyny Teya pro vlastní integraci](https://help.teya.com/hc/cs-cz/articles/47742512702353-Vytvo%C5%99te-si-vlastn%C3%AD-integraci-s-Teya)
2. Vyberte svoji provozovnu a v sekci **Integrations** vytvořte přístupové údaje pro e-commerce API. Připravte si **Store ID** vybrané provozovny, **Client ID** a **Client Secret**. Osobní e-mail a heslo slouží pouze k přihlášení do portálu. Brunch Era si přístupový token pro API obstará sama pomocí `client_credentials` a oprávnění `checkout/sessions/create` a `checkout/sessions/id/get`. [Návod pro Hosted Checkout](https://docs.teya.com/online-payments/hosted-checkout/get-started)
3. U stejné provozovny zaregistrujte webhook pro `payment.succeeded.v1`. Pro produkci zadejte přesně `https://brunchera.cz/api/payments/teya/webhook`. U testovací provozovny použijte adresu z administrace testovacího obchodu. Z konfigurace právě vytvořeného webhooku zkopírujte jeho veřejný podpisový klíč. Aplikace přijímá RSA klíč o délce alespoň 2048 bitů včetně řádků `-----BEGIN PUBLIC KEY-----` a `-----END PUBLIC KEY-----`. Endpoint musí přijímat veřejné požadavky POST přes HTTPS a předat původní tělo i hlavičku `x-teya-signature`. [Webhooky Teya](https://docs.teya.com/online-payments/webhooks)

### Zadání údajů do obchodu

1. V administraci správce otevřete **Platby Teya**. V produkci je sekce na [brunchera.cz/admin/#teya-settings](https://brunchera.cz/admin/#teya-settings). Zkontrolujte zobrazené prostředí a adresu webhooku.
2. Vyplňte **Store ID**, **Client ID**, **Client Secret** a **Veřejný klíč webhooku (PEM)**. Údaje můžete uložit předem s vypnutou volbou **Nabízet online platbu zákazníkům**. Formulář po uložení zobrazuje pouze identifikátory. Při další úpravě ponechte pole s tajemstvím a podpisovým klíčem prázdná pro zachování uložených hodnot. Změna Client ID vyžaduje nový Client Secret. Při výměně veřejného klíče začne server okamžitě přijímat podpisy novým klíčem. Dřívější platební relace nadále ověřuje také přes API.
3. Pro aktivaci zaškrtněte **Nabízet online platbu zákazníkům** a klikněte na **Uložit nastavení**. Server ověří přihlášení k OAuth API pomocí Client ID a Client Secret. Správnost Store ID ověřte porovnáním s vybranou provozovnou v portálu. Při zapnutých platbách je Store ID uzamčené. Pokud ještě nevznikl žádný platební pokus, lze chybu opravit po vypnutí plateb. Změňte Store ID, vložte Client Secret a veřejný klíč webhooku správné provozovny, uložte vypnuté nastavení a teprve poté platby znovu zapněte. Po prvním pokusu zůstává Store ID uzamčené i po vypnutí plateb. Server tak může dál ověřovat rozpracované i pozdní úhrady.
4. Nejdříve na samostatném stagingu projděte nákup s testovací kartou Teya. Ověřte úspěch a zamítnutí, návrat z brány a zpracování otevřené platby po restartu. U úspěšné platby ověřte doručení podepsaného webhooku (HTTP 204) a ve stejné objednávce v administraci částku, stav **Zaplaceno** a doklad s identifikátorem transakce. Aplikace průběžně ověřuje známé relace také přes API, proto samotný stav objednávky nepotvrzuje doručení webhooku. Po ověření připravte a zapněte produkční údaje v produkčním obchodu. Obě instalace používají vlastní databázi, konfiguraci i webhook. [Testovací karty a scénáře Teya](https://docs.teya.com/online-payments/testing)

### Provozní nastavení a obnova VPS

Docker Compose připojuje samostatný svazek `teya_settings` do `/var/lib/brunch/teya`. Proměnná `TEYA_ADMIN_CONFIG_DIR` odkazuje na tento adresář. Aplikace běžící pod UID 10001 do něj ukládá `settings.json` s oprávněním `0600`. Uložení přes administraci se projeví za běhu. Soubor obsahuje Client Secret. Při obnově na jiném VPS obnovte i tento svazek z chráněné provozní zálohy nebo znovu zadejte údaje v administraci. Záloha PostgreSQL zahrnuje objednávky a platby, soubor z tohoto svazku je třeba zálohovat samostatně.

U instalace s výslovně nastaveným `TEYA_ENVIRONMENT` má přednost konfigurace na VPS. Stránka **Platby Teya** pak zobrazuje stav pouze pro čtení. Správce serveru v této variantě upraví odpovídající položky stávajícího `/etc/brunch/brunch.env`. Produkční nastavení používá následující hodnoty a vlastní identifikátory z portálu.

```dotenv
APP_ENV=production
DOMAIN=brunchera.cz
TEYA_ENVIRONMENT=production
TEYA_STORE_ID=NAHRADIT_STORE_ID
TEYA_CLIENT_ID=NAHRADIT_CLIENT_ID
TEYA_CLIENT_SECRET_FILE=/run/brunch-secrets/teya-client-secret
TEYA_WEBHOOK_PUBLIC_KEY_FILE=/run/brunch-secrets/teya-webhook-public.pem
TEYA_WEBHOOK_PREVIOUS_PUBLIC_KEY_FILE=
```

Compose odvodí `PUBLIC_URL` z `DOMAIN`. Při výchozím `SECRETS_DIR=/etc/brunch/secrets` uložte samotný Client Secret na VPS do `/etc/brunch/secrets/teya-client-secret` pod UID/GID `10001:10001` s oprávněním `0600` nebo `0400`. Veřejný klíč webhooku uložte jako `/etc/brunch/secrets/teya-webhook-public.pem`, čitelný pro UID 10001. Oba musí být běžné soubory přímo v tomto adresáři. V proměnných `_FILE` jsou cesty platné **uvnitř kontejneru**. Při rotaci lze dočasně připojit předchozí veřejný klíč přes `TEYA_WEBHOOK_PREVIOUS_PUBLIC_KEY_FILE`. Údaje a klíče spravujte mimo Git a veřejně přístupné soubory.

Po změně souborové konfigurace spusťte `sudo /opt/brunch/current/deploy/brunch.sh check` a `sudo /opt/brunch/current/deploy/brunch.sh restart`. Kontrola ověří místní konfiguraci a formát klíčů. Přístup k Teya a zpracování celé platby ověřte postupem výše. Stagingová instalace používá `APP_ENV=staging`, vlastní `DOMAIN` a testovací údaje. Pokud používá souborovou konfiguraci, nastavte také `TEYA_ENVIRONMENT=staging`. [Nasazení na VPS](zoner-cloud.md)

## Restart, výpadky a opakovaná oznámení

| Okamžik přerušení | Obnova |
| --- | --- |
| Před potvrzením databázové transakce objednávky | Objednávka, sklad i platební úloha se vrátí společně. Opakování se stejným klíčem je bezpečné. |
| Po uložení objednávky, před voláním Teya | Úloha i termín jsou v PostgreSQL. Pracovník ji načte po startu, po termínu už novou platební relaci nevytvoří. |
| Teya založila relaci, odpověď se ztratila | Opakuje se stejné tělo a stejné uložené `Idempotency-Key`, nikdy nový klíč. |
| Po otevření platební stránky | Relace Teya a její vazba na objednávku už jsou v databázi. Platba pokračuje u Teya i bez běžícího serveru Brunch Era. |
| Webhook přijde během výpadku | Teya oznámení opakuje. Po startu současně běží vlastní dotazování známých relací, takže samotné vyčerpání opakování webhooku neztratí známou platbu. |
| Po přijetí webhooku, před ověřením platby | Podpisem ověřené oznámení i úloha jsou trvale uložené před odpovědí 204. Po startu se stav ověří v API. |
| Během přijetí platby do objednávky | Úhrada, stav, historie a e-mailová fronta se potvrdí společně nebo se společně vrátí. |
| Po potvrzení v databázi, před odpovědí | Další oznámení ani kontrola nevytvoří druhou úhradu nebo druhé potvrzení objednávky. |

Úlohy mají dvouminutový zámek s identifikátorem pracovníka. Opuštěný zámek po pádu vyprší. Starý pracovník nesmí přepsat výsledek nového. Aktivní relace se kontrolují přibližně po 30 sekundách. Při selhání API se odstup zvyšuje od 15 sekund až k hodině, pro známé relace bez konečného stavu se pokračuje i po restartu.

Teya dokumentuje celkem šest pokusů o webhook, poslední přibližně 9 hodin a 20 minut po prvním. Nenahrazuje to vlastní trvalou frontu ani dohled. Podpis se ověřuje přes přesné původní bajty těla pomocí RSA PKCS#1 v1.5 a SHA-256, hlavička `x-teya-signature` je Base64. Podpis sám ještě neznamená přijetí objednávky. Pracovník vždy ověří přes OAuth API relaci, provozovnu, referenci objednávky, částku, měnu, typ `SALE` a kombinaci `COMPLETED/SUCCESS`. Samotná autorizace, cizí provozovna nebo úspěšná návratová URL nestačí.

Identifikátor neznámé relace z oznámení se ukládá pouze jako kandidát. Dokud server neověří provozovnu a další údaje u Teya, nesmí nahradit skutečnou relaci objednávky. To chrání obnovu i pro případ, že Teya používá podpisový klíč společný více obchodníkům.

Teya v ověřené dokumentaci neuvádí dobu uchování idempotentních požadavků. Proto požadavek bez známého ID relace po konci lhůty objednávky nebo starší než hodinu nepouštíme automaticky znovu, přejde do `review`. Je to konzervativní místní hranice, nikoli záruka Teya o době uchování klíče. Pozdější správně podepsané oznámení umí dodat kandidáta relace a obnovit ověření. Pro tuto výjimečnou situaci musí obsluha nejprve dohledat stav v Teya, nesmí pouze vytvořit novou platbu nebo označit objednávku za uhrazenou.

## Provozní dohled

Detail online objednávky v administraci ukazuje stav platebního procesu, čas poslední kontroly a případný důvod potřeby kontroly. Po ověření úhrady obsahuje také oddíl „Přijatá online platba“ s částkou, měnou, identifikátorem transakce Teya, identifikátorem relace a časem ověření. Údaje se čtou z trvalé tabulky `payment_receipts`, zachovají se po restartu a jsou dostupné pouze správci. Záznam vzniká i pro pozdní platbu uzavřené objednávky, spolu s upozorněním k ručnímu vyřešení.

Sledujte dlouho čekající objednávky, stav `review`, chyby pracovníka a dostupnost databáze. `configuration_changed` znamená, že uložená provozovna nebo prostředí neodpovídá konfiguraci. `provider_data_mismatch` znamená nesoulad autoritativních údajů. `receipt_conflict` signalizuje konflikt jedinečnosti úhrady. `create_outcome_unknown` vyžaduje dohledání relace. `order_deadline_passed` znamená, že po lhůtě už nebyla založena nová relace. `paid_expired_order` a `paid_cancelled_order` označují přijaté peníze k již uzavřené objednávce. Tyto stavy se nesmějí obcházet ruční změnou `payment_status`.

Zrušená nebo expirovaná objednávka, u níž později API prokáže úhradu, má doklad o přijatých penězích uložený a přejde platebním procesem do `review`. Objednávka se automaticky znovu neotevře. Obsluha i zákazník dostanou upozornění právě jednou. Obsluha musí vyřešit peníze, případně refundaci přes Teya. Vlastní refundace a automatická synchronizace pozdějších refundací či chargebacků nejsou součástí této integrace.

Zálohovat PostgreSQL včetně platebních tabulek a e-mailové fronty. Nemažte platební tabulky při restartu ani neobnovujte samotné objednávky bez plateb. Příjem peněz nelze bezpečně obnovit z paměti aplikace nebo ze session prohlížeče.

Zákaznický prohlížeč uchovává v session storage původní klíč a uloženou objednávku. Po návratu pouze dotazuje server. Ztráta této session zabrání obnovení přístupu hosta v daném prohlížeči, nezruší uloženou platbu, potvrzení e-mailem ani serverové ověřování. Stavová cesta neposkytuje osobní údaje a vyžaduje původní náhodný klíč v JSON těle, nikdy v URL.

## Ověření a zdroje

Místní testy používají skutečný PostgreSQL, HTTP server a simulátor dokumentovaného Teya API s RSA podpisy. Prohlížečové testy spouštějí skutečnou aplikaci s řízenými odpověďmi API. Skutečný účet Teya, staging platba a produkční HTTPS webhook zatím nebyly dostupné, tyto kroky jsou nezbytné před zapnutím plateb zákazníkům.

- [Teya: vlastní integrace v ČR](https://help.teya.com/hc/cs-cz/articles/47742512702353-Vytvo%C5%99te-si-vlastn%C3%AD-integraci-s-Teya)
- [Hosted Checkout a OAuth](https://docs.teya.com/online-payments/hosted-checkout/get-started)
- [Online Payments API](https://docs.teya.com/apis/online-payments/apis)
- [Webhooky, podpis a opakování](https://docs.teya.com/online-payments/webhooks)

Postup získání přístupových údajů, registrace webhooku a testování podle dokumentace Teya byl ověřen 10. 12. 2026.
