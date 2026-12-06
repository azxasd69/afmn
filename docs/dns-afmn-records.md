# DNS-записи afmn.tech

Состояние на 06.12.2026. A-записи и TLS уже работают; записи ниже нужно добавить в панели reg.ru (API с этой машины закрыт по IP, вход в панель требует пароля владельца).

| Тип | Имя | Значение | TTL | Статус |
|---|---|---|---|---|
| A | `@` | `91.188.222.193` | 86400 | есть |
| A | `www` | `91.188.222.193` | 86400 | есть |
| MX | `@` | `10 afmn.tech.` | 3600 | добавить |
| TXT | `@` | `v=spf1 a mx ip4:91.188.222.193 ~all` | 3600 | добавить |
| TXT | `mail._domainkey` | `v=DKIM1;h=sha256;k=rsa;p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAtabW+peSZ8iJaa+YX/5m/lJPE9xKEAjDbiCQ0AMMmLC3toX/XHoXzxLEvbQ5sLXWCA3UUiaQxlCQlKcrrEEIicdxal3o1IbU0Wa0Q8PNE56Xexbdg69s+vUP0IU0bklKjxt4ExWMMrZywPr5/5MDeulRp7BKyp0kvr19LctdMlzqdGuOPF0EyDtQyb+Ng/oNtik+he2GIlneOPwEBse8V+IlfUP7rlnE8ez4HPMuz222Q/aWlRsyblNRtBUutU8hmez7CLd1jO+KWN0Hse07ZNNS+DaDsjoHV2JadCCFtq5wAowuo4wqvtWgY60N71heNzz0/INnAqAb7Yeg3xWXrwIDAQAB` | 3600 | добавить |
| TXT | `_dmarc` | `v=DMARC1; p=none; rua=mailto:security@afmn.tech; adkim=s; aspf=s` | 3600 | добавить |
| CAA | `@` | `0 issue "letsencrypt.org"` | 3600 | добавить |

## Почему так

- MX указывает на сам `afmn.tech` (A уже есть), почту принимает Postfix на VPS: домен добавлен в `virtual_alias_domains`, ящики `security@` и `hello@` пересылаются на Gmail владельца и локального root.
- DKIM: ключ 2048 бит, селектор `mail`, файл `/etc/dkimkeys/afmn.tech.private`, подпись включена в OpenDKIM (`signing.table`, `key.table`).
- SPF разрешает только этот VPS. Исходящая почта с VPS к Gmail может попадать под 421 (низкая репутация IP); для важных писем использовать Gmail-канал с рабочей машины.
- DMARC начинается с `p=none`, чтобы собрать отчёты, затем `p=quarantine`.

## DNSSEC

1. В панели reg.ru включить DNSSEC для зоны `afmn.tech`, получить DS-запись.
2. Передать DS регистратору зоны `.tech` (reg.ru делает это в интерфейсе домена).
3. Проверить: `dig +dnssec afmn.tech DNSKEY`, `dig DS afmn.tech`, `delv @8.8.8.8 afmn.tech`.
4. Включать после того, как MX, SPF и DKIM проверены: ошибка в DS ломает весь домен.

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

Код 0 означает, что все девять проверок прошли: A, MX, SPF, DKIM, DMARC, CAA, DS, DNSKEY.

## DNSSEC в reg.ru

1. Карточка домена, раздел DNSSEC: включить подпись зоны.
2. reg.ru формирует DS и передаёт его в реестр `.tech`; отдельно вводить DS обычно не нужно, сверить с `dig DS afmn.tech`.
3. Проверить: `dig +dnssec afmn.tech DNSKEY`, `dig DS afmn.tech`, затем `delv @8.8.8.8 afmn.tech`.
4. Включать после MX, SPF и DKIM: ошибка в DS ломает весь домен, и почта перестанет приниматься.
