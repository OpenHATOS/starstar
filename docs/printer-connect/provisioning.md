# Pointing a printer at Starstar

How to make a printer talk to Starstar instead of Prusa Connect, using only the
settings the stock 8.0.3 firmware already has. Nothing here needs a custom
firmware build. Protocol detail is in [`wire-protocol.md`](wire-protocol.md).

Source: `src/connect/marlin_printer.cpp`, `src/connect/tls/tls.cpp`,
`src/connect/connection_cache.cpp`, `src/gui/screen_menu_connect.cpp`
(firmware `v8.0.3`). Not yet exercised on a real printer.

## 1. What the printer stores

| Setting | INI key | Default | Limit |
|---|---|---|---|
| Server host | `hostname` | `buddy-a.connect.prusa3d.com` | 35 chars accepted by the INI parser, but **20 stored** (see 4) |
| Port | `port` | 443 | 0-65535; `0` means 443 with TLS, 80 without |
| TLS | `tls` | on | `1`/`true`/`0`/`false` |
| Custom CA | `custom_cert` | off | `1`/`true`/`0`/`false` |
| Token | `token` | empty | 20 chars |
| Proxy host | `proxy_hostname` | empty | 30 chars |
| Proxy port | `proxy_port` | 0 | |
| Enabled | not in the INI | off | set on the printer screen |

All keys live in the INI section `[service::connect]`. "Enabled" is deliberately
not loadable from the file: the user switches it on at the printer.

## 2. INI file

Place `prusa_printer_settings.ini` in the **root** of a USB stick:

```ini
[service::connect]
hostname = starstar.lan
port = 8443
tls = 1
custom_cert = 1
token = 0123456789abcdefghij
```

For plain HTTP on a trusted LAN:

```ini
[service::connect]
hostname = 192.168.1.50
port = 8080
tls = 0
token = 0123456789abcdefghij
```

The file is read when the user picks **Load Settings** in the printer's
**Connect** menu. (The network setup wizard also reads the same file for Wi-Fi
settings; whether it applies the Connect section there has not been checked, so
use the Connect menu.) The load succeeds only if the file contains at least one recognised key.
Unrecognised keys are ignored. A malformed value in a recognised key aborts the
whole load (the printer shows "Failed to load config").

If `custom_cert = 1`, the printer also copies `connect.der` from the stick root
to its internal storage. The copy failing aborts the load.

## 3. Steps on the printer

1. Put the stick with the INI (and `connect.der` if used) into the printer.
2. **Connect** menu, **Load Settings**. Expect "Loaded successfully".
3. Switch **Enabled** on in the same menu.
4. The status line goes from "Connecting" to "OK" when the WebSocket is up.
   A wrong token shows an authentication error. A bad certificate shows a TLS
   error.

To use the registration code flow instead of a pre-set `token`, leave `token` out
and press **Register** in the Connect menu. The printer shows a code. See
section 2 of the wire protocol.

The Connect host, port, TLS and token items are flagged as network settings in
the firmware's config store, so a factory reset of the network settings very
likely returns them to the Prusa Connect defaults (not tested).

## 4. Limits that matter

* **Host length.** The stored host is 20 characters. The INI parser accepts up
  to 35 because it shortens the known Prusa suffixes `connect.prusa3d.com` and
  `prusa3d.com` to two bytes. Starstar's host has no such suffix, so treat **20
  characters as the real limit** for a custom host. An IPv4 address (at most
  15) always fits. How a longer name behaves has not been tested. Plan for it
  to be cut off.
* **Token length.** At most 20 characters. Generate tokens of exactly 20
  URL-safe characters, never longer.
* **Proxy.** If `proxy_hostname` is set, the TLS connection goes through that
  proxy. It is not needed for Starstar.
* **One server.** The printer holds one Connect configuration. Pointing it at
  Starstar replaces Prusa Connect on that printer.
* **PrusaLink stays on.** This mode does not turn PrusaLink off. Starstar's
  existing polling keeps working. The `INFO` event even reports the PrusaLink
  password (`api_key`), so Starstar can capture it.

## 5. TLS requirements

The printer verifies the server strictly (`MBEDTLS_SSL_VERIFY_REQUIRED`):

* **TLS 1.2 only.** TLS 1.0, 1.1 and 1.3 are not offered.
* **One cipher suite:** `TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256`. The server
  certificate must therefore be an **ECDSA** certificate (P-256 is the safe
  choice). An RSA-only server cannot complete the handshake.
* The certificate must name the configured `hostname` (as a SAN, and an IP
  address needs an IP SAN). The hostname is sent for verification.
* The trust anchor is either the Prusa CA built into the firmware or the
  `connect.der` file when `custom_cert = 1`. `connect.der` must be a single
  certificate in **DER** form (not PEM):

  ```sh
  openssl x509 -in ca.pem -outform der -out connect.der
  ```

* Certificate dates are checked, so the printer's clock must be right (it syncs
  over SNTP).
* Let's Encrypt and other public CAs will **not** work unless their root is in
  `connect.der`, and only an ECDSA chain works.

A small private CA is the practical choice: create an ECDSA CA, sign the
Starstar server certificate with it, and put the CA certificate on every stick as
`connect.der`.

Whether a self-signed server certificate used directly as `connect.der` is
accepted has not been tested.

Plain HTTP (`tls = 0`) skips all of this and sends the token in the clear. Use it
only on a network you trust.

## 6. Making Starstar issue tokens

Starstar should create tokens itself, so that a leaked INI can be revoked:

* 20 characters from `[A-Za-z0-9]`, from a CSPRNG.
* Store only a hash. Compare in constant time.
* One token per printer record. `SET_TOKEN` (wire protocol, section 6) rotates it
  over the live connection.
* The printer record keeps the `fingerprint`, so a token copied to another
  printer fails the fingerprint check.
