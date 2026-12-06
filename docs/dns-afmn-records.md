# DNS-записи afmn.tech

Состояние на 06.12.2026: A-записи и TLS работают, MX, SPF, DKIM, DMARC и CAA внесены в панели reg.ru и подтверждены проверкой. DNSSEC для зоны .tech в reg.ru включить нельзя, причины и варианты ниже.

| Тип | Имя | Значение | TTL | Статус |
|---|---|---|---|---|
| A | `@` | `91.188.222.193` | 86400 | есть |
| A | `www` | `91.188.222.193` | 86400 | есть |
| MX | `@` | `10 afmn.tech.` | 3600 | добавлено, проверено |
| TXT | `@` | `v=spf1 a mx ip4:91.188.222.193 ~all` | 3600 | добавлено, проверено |
| TXT | `mail._domainkey` | `v=DKIM1;h=sha256;k=rsa;p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAtabW+peSZ8iJaa+YX/5m/lJPE9xKEAjDbiCQ0AMMmLC3toX/XHoXzxLEvbQ5sLXWCA3UUiaQxlCQlKcrrEEIicdxal3o1IbU0Wa0Q8PNE56Xexbdg69s+vUP0IU0bklKjxt4ExWMMrZywPr5/5MDeulRp7BKyp0kvr19LctdMlzqdGuOPF0EyDtQyb+Ng/oNtik+he2GIlneOPwEBse8V+IlfUP7rlnE8ez4HPMuz222Q/aWlRsyblNRtBUutU8hmez7CLd1jO+KWN0Hse07ZNNS+DaDsjoHV2JadCCFtq5wAowuo4wqvtWgY60N71heNzz0/INnAqAb7Yeg3xWXrwIDAQAB` | 3600 | добавлено, проверено |
| TXT | `_dmarc` | `v=DMARC1; p=none; rua=mailto:security@afmn.tech; adkim=s; aspf=s` | 3600 | добавлено, проверено |
| CAA | `@` | `0 issue "letsencrypt.org"` | 3600 | добавлено, проверено |

## Почему так

- MX указывает на сам `afmn.tech` (A уже есть), почту принимает Postfix на VPS: домен добавлен в `virtual_alias_domains`, ящики `security@` и `hello@` пересылаются на Gmail владельца и локального root.
- DKIM: ключ 2048 бит, селектор `mail`, файл `/etc/dkimkeys/afmn.tech.private`, подпись включена в OpenDKIM (`signing.table`, `key.table`).
- SPF разрешает только этот VPS. Исходящая почта с VPS к Gmail может попадать под 421 (низкая репутация IP); для важных писем использовать Gmail-канал с рабочей машины.
- DMARC начинается с `p=none`, чтобы собрать отчёты, затем `p=quarantine`.

## DNSSEC: ограничение reg.ru

Проверено 06.12.2026 по официальной справке reg.ru: услуга DNSSEC работает только для зон `.ru`, `.su`, `.рф`, `.com`, `.net`, `.name` и требует Premium DNS. Для `.tech` включение в панели недоступно, раздела DNSSEC в карточке домена нет.

Варианты, которые остаются:

1. Перенести DNS на Cloudflare (бесплатно, DNSSEC для `.tech` поддерживается), сменить NS в reg.ru, затем попросить поддержку reg.ru опубликовать DS в реестре `.tech`. Риск: reg.ru может отказать, так как услуга для этой зоны не предусмотрена.
2. Перенести домен к регистратору, который поддерживает DNSSEC для `.tech` (например, Namecheap), и включить DNSSEC там.
3. Оставить зону без DNSSEC и зафиксировать риск. Этот вариант выбран владельцем 06.12.2026: зона остаётся на reg.ru, DNSSEC не включён.

Порядок проверки после включения: `dig +dnssec afmn.tech DNSKEY`, `dig DS afmn.tech`, `delv @8.8.8.8 afmn.tech`. Включать только после MX, SPF и DKIM: ошибка в DS ломает весь домен и почту.

## Проверка

```bash
dig MX afmn.tech +short
dig TXT afmn.tech +short
dig TXT mail._domainkey.afmn.tech +short
dig TXT _dmarc.afmn.tech +short
dig CAA afmn.tech +short
```

Ожидаемо: один MX, один SPF, один DKIM, один DMARC, один CAA. После добавления отправить письмо на `security@afmn.tech` и проверить, что оно дошло на Gmail с подписью DKIM.
## Блок для панели reg.ru

Поля панели: тип, имя (без домена), значение. Для TXT значение вставлять без внешних кавычек; если панель просит кавычки, вставить как показано.

| Тип | Имя | Значение |
|---|---|---|
| MX | `@` | `10 afmn.tech.` |
| TXT | `@` | `v=spf1 a mx ip4:91.188.222.193 ~all` |
| TXT | `mail._domainkey` | значение DKIM из таблицы выше (начинается с `v=DKIM1;h=sha256;k=rsa;p=`) |
| TXT | `_dmarc` | `v=DMARC1; p=none; rua=mailto:security@afmn.tech; adkim=s; aspf=s` |
| CAA | `@` | `0 issue "letsencrypt.org"` |

Проверка после сохранения (зона применяется около минуты):

```powershell
C:\Python314\python.exe D:\AFM\tools\net\check_dns.py
```

Код 0 означает, что семь проверок прошли: A, MX, SPF, DKIM, DMARC, CAA. Флаг `--dnssec` добавляет DS и DNSKEY.
