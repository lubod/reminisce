# Static Website: `www.openreminisce.org`

Zero-dependency static site for Reminisce, including the required Google Play Store URLs:

- `https://www.openreminisce.org/`: landing page (`index.html`)
- `https://www.openreminisce.org/privacy`: Privacy Policy (`privacy.html`)
- `https://www.openreminisce.org/account-deletion`: Account & Data Deletion (`account-deletion.html`)

## 1. DNS Setup (AWS Route53)

In your Route53 hosted zone for `openreminisce.org`, point both records to **`<vps-host>` (`<VPS_PUBLIC_IP>`)**:

| Record name | Type | Value | TTL |
|---|---|---|---|
| `openreminisce.org` | `A` | `<VPS_PUBLIC_IP>` | `300` |
| `www.openreminisce.org` | `CNAME` | `openreminisce.org` | `300` |

Verify propagation:

```bash
dig +short openreminisce.org A
dig +short www.openreminisce.org A
```

## 2. Deployed Setup on `<vps-host>` (Traefik + `nginx:alpine`)

The site runs as the `openreminisce-site` container behind the existing `traefik:v3.6` reverse proxy in `~/docker-compose.yml`, which automatically provisions and renews the Let's Encrypt TLS certificate (once DNS points to `<VPS_PUBLIC_IP>`) and redirects `http://` + `https://openreminisce.org` → `https://www.openreminisce.org`.

To update the live site after editing `site/`, the maintainer runs this on the development machine:

```bash
release openreminisce            # send the files over SSH, they wait there for approval
release openreminisce --status   # what is live and what is waiting
```

and approves them on `<vps-host>` with `approve openreminisce` (`--rollback` returns to the previous version). It puts the public files from `site/` to `/home/ubuntu/openreminisce/html/` on `<vps-host>` and `nginx.conf` next to them. Nginx tests the config before it is loaded, and the previous files come back when something is wrong. `README.md` and `nginx.conf.example` are never published.

*(A standalone host-Nginx alternative is kept in `nginx.conf.example`.)*

## 3. Verify Live HTTPS

```bash
curl -fsSI https://www.openreminisce.org/
curl -fsSI https://www.openreminisce.org/privacy
curl -fsSI https://www.openreminisce.org/account-deletion
```
