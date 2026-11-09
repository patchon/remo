
## Example Deployments

### Cloudflare Tunnel and nginx

> [!NOTE]
> Below is a complete example of a deployment for everyday use

* From anywhere the page is reached through Cloudflare, behind a sign-in 
  with your identity provider (Google, for example), with no port open on the router.

* On the local network the same name goes straight to nginx, with basic authentication.

```mermaid
flowchart TB
    remote(["<b>Browser, anywhere</b>"])
    lan(["<b>Browser on the local network</b>"])
    edge["<b>Cloudflare</b><br/>TLS for rdp.example.com<br/>Access: sign-in with<br/>your identity provider"]

    subgraph host["The RDP host"]
        cfd["<b>cloudflared</b><br/>dials out, so no port is open<br/>checks the Access token"]
        ngt["<b>nginx</b><br/>127.0.0.1:8091<br/>plain HTTP on loopback"]
        ngl["<b>nginx</b><br/>0.0.0.0:443, TLS<br/>basic auth, LAN only"]
        proxy["<b>remo-proxy</b><br/>127.0.0.1:8081"]
        grd[("<b>gnome-remote-desktop</b><br/>127.0.0.1:3389")]
    end

    remote -- "HTTPS and WebSocket" --> edge
    edge -- "tunnel" --> cfd
    cfd --> ngt
    lan -- "HTTPS and WebSocket<br/>local DNS answer" ----> ngl
    ngt --> proxy
    ngl --> proxy
    proxy -- "TCP" --> grd

    classDef browser fill:#334155,stroke:#0f172a,color:#ffffff
    classDef cloudflare fill:#f38020,stroke:#b45309,color:#ffffff
    classDef nginx fill:#15803d,stroke:#14532d,color:#ffffff
    classDef proxy fill:#0f766e,stroke:#134e4a,color:#ffffff
    classDef server fill:#1d4ed8,stroke:#1e3a8a,color:#ffffff
    class remote,lan browser
    class edge,cfd cloudflare
    class ngt,ngl nginx
    class proxy proxy
    class grd server
    style host fill:#64748b14,stroke:#64748b,stroke-width:2px
```

| Hop | Listens on | Its job |
|---|---|---|
| Cloudflare edge and Access | `rdp.example.com:443` | Public TLS. Signs you in before any request reaches the host. |
| cloudflared | nothing, it dials out | Carries requests down the tunnel. Refuses any without a valid Access token for this application. |
| nginx, tunnel side | `127.0.0.1:8091` | Pins `Host`, passes the client's address on, limits connections per client |
| nginx, LAN side | `0.0.0.0:443` | The same, plus TLS, basic authentication and an allowlist of LAN addresses |
| remo-proxy | `127.0.0.1:8081` | Serves the page. Checks the Origin, the target and RDP's shape, sends the certificate policy, relays. |
| gnome-remote-desktop | `127.0.0.1:3389` | The RDP server. The browser's TLS ends here. |

> [!IMPORTANT]
Every hop carries the RDP session as the browser's TLS records, which only the RDP server can read.

The names and addresses below are examples: replace `rdp.example.com`, the
ports and `192.168.0.0/24` with your own.

### 1. gnome-remote-desktop

Run it in system mode, which offers the login screen and then hands the
connection over to the user's own session:

```sh
sudo grdctl --system rdp enable
sudo grdctl --system rdp set-credentials <rdp-user> <rdp-password>
sudo systemctl enable --now gnome-remote-desktop.service
sudo grdctl --system status                # the certificate it uses
```

The RDP credential is grd's own, not an account on the machine. It takes you
to the login screen, where you sign in with a real account. grd makes a
self-signed certificate when it is given none; take its pin as
[in the README](../readme.md#get-the-servers-pin). Keep port 3389 closed in the
host's firewall: the proxy reaches it over loopback.

### 2. remo-proxy

Install the binary as in [Standalone](../readme.md#standalone), and this unit, with your
host name in `--allowed-origin` and grd's pin in `--server-pin`:

```ini
# /etc/systemd/system/remo-proxy.service
[Unit]
Description=remo-proxy, RDP in the browser
After=network.target gnome-remote-desktop.service

[Service]
ExecStart=/usr/local/bin/remo-proxy \
    --listen 127.0.0.1:8081 \
    --allow 127.0.0.1:3389 \
    --server-pin sha256//REPLACE-WITH-YOUR-SERVERS-PIN= \
    --allowed-origin https://rdp.example.com \
    --trusted-proxy 127.0.0.1 \
    --max-sessions 4 \
    --max-sessions-per-client 3 \
    --keepalive-interval 30 \
    --idle-timeout 14400
Environment=RUST_LOG=info
Restart=on-failure
RestartSec=5s

# The proxy needs no state, no privileges and no network beyond loopback.
DynamicUser=yes
IPAddressDeny=any
IPAddressAllow=localhost
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictNamespaces=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
SystemCallFilter=@system-service

[Install]
WantedBy=multi-user.target
```

The proxy needs no network beyond loopback here, which `IPAddressDeny` and
`IPAddressAllow` hold it to. The flags that matter for this setup:

- `--listen 127.0.0.1:8081`: only nginx reaches the proxy.
- `--allowed-origin https://rdp.example.com`: only the page from your own
  name may open a session.
- `--trusted-proxy 127.0.0.1`: believe nginx's `X-Forwarded-For`, so the log
  names the person and not nginx.
- `--keepalive-interval 30`: Cloudflare closes a WebSocket that has been
  silent for about 100 seconds, and a still desktop can be that quiet.
- `--idle-timeout 14400`: with the keepalive keeping the path open, a session
  ends after four hours with no data at all.

### 3. nginx

One file with both servers. The proxy sends its own Content-Security-Policy,
`X-Content-Type-Options` and `Cache-Control` headers, so nginx adds only
HSTS and a referrer policy. Do not add a `Permissions-Policy` that denies
`fullscreen`, `window-management` or the clipboard: the page uses all three.

```nginx
# /etc/nginx/conf.d/remo.conf

# Behind the tunnel every request comes from 127.0.0.1, so the tunnel side
# counts connections by Cloudflare's client address instead.
limit_conn_zone $binary_remote_addr    zone=remo_lan:1m;
limit_conn_zone $http_cf_connecting_ip zone=remo_tunnel:1m;

# From anywhere: cloudflared connects here, after Access has signed the user in.
server {
    listen 127.0.0.1:8091;
    server_name rdp.example.com;

    limit_conn remo_tunnel 16;

    add_header Strict-Transport-Security "max-age=31536000" always;
    add_header Referrer-Policy "no-referrer" always;

    location / {
        proxy_pass http://127.0.0.1:8081;
        proxy_http_version 1.1;
        proxy_set_header Host rdp.example.com;
        proxy_set_header X-Forwarded-For $http_cf_connecting_ip;
    }

    # The session itself: a WebSocket that stays open for hours.
    location = /ws {
        proxy_pass http://127.0.0.1:8081;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host rdp.example.com;
        proxy_set_header X-Forwarded-For $http_cf_connecting_ip;
        proxy_buffering off;
        # Far above the proxy's 30-second keepalive, so nginx never cuts a live session.
        proxy_read_timeout 900s;
        proxy_send_timeout 900s;
    }
}

# At home (optional): the local DNS sends rdp.example.com straight to this host.
server {
    listen 443 ssl;
    listen [::]:443 ssl;
    http2 on;
    server_name rdp.example.com;

    ssl_certificate     /etc/letsencrypt/live/rdp.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/rdp.example.com/privkey.pem;

    allow 192.168.0.0/24;
    deny all;
    auth_basic "rdp.example.com";
    auth_basic_user_file /etc/nginx/remo.htpasswd;
    limit_conn remo_lan 16;

    add_header Strict-Transport-Security "max-age=31536000" always;
    add_header Referrer-Policy "no-referrer" always;

    location / {
        proxy_pass http://127.0.0.1:8081;
        proxy_http_version 1.1;
        proxy_set_header Host rdp.example.com;
        proxy_set_header X-Forwarded-For $remote_addr;
        # The proxy has no use for the basic-auth credential, so it is not handed on.
        proxy_set_header Authorization "";
    }

    location = /ws {
        proxy_pass http://127.0.0.1:8081;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host rdp.example.com;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header Authorization "";
        proxy_buffering off;
        proxy_read_timeout 900s;
        proxy_send_timeout 900s;
    }
}
```

```sh
sudo htpasswd -B -c /etc/nginx/remo.htpasswd <user>   # the LAN side's basic auth
sudo nginx -t && sudo systemctl reload nginx
```

The LAN side's certificate can come from Let's Encrypt over Cloudflare's DNS,
so no port 80 has to be open:

```sh
sudo certbot certonly --authenticator dns-cloudflare \
    --dns-cloudflare-credentials /etc/letsencrypt/cloudflare.ini \
    -d rdp.example.com
```

### 4. Cloudflare Access

In the Zero Trust dashboard, under Access, add a **self-hosted application**:

- **Domain:** `rdp.example.com`
- **Policy:** Allow, with the email addresses or group that may use it
- **Identity provider:** yours, for example Google. Turn on instant
  authentication when there is only one.
- **Session duration:** a working day suits, for example 24 hours.

Copy the application's **Audience (AUD) tag**, and note your **team name**,
the first part of `<team>.cloudflareaccess.com`. cloudflared needs both.

### 5. Cloudflare Tunnel

```sh
cloudflared tunnel login                              # authorise this machine for your zone
cloudflared tunnel create remo                        # writes ~/.cloudflared/<TUNNEL-ID>.json
cloudflared tunnel route dns remo rdp.example.com     # a proxied CNAME to the tunnel
sudo mkdir -p /etc/cloudflared
sudo mv ~/.cloudflared/<TUNNEL-ID>.json /etc/cloudflared/
```

```yaml
# /etc/cloudflared/config.yml
tunnel: <TUNNEL-ID>
credentials-file: /etc/cloudflared/<TUNNEL-ID>.json

ingress:
  - hostname: rdp.example.com
    service: http://127.0.0.1:8091
    originRequest:
      # cloudflared itself refuses a request that carries no valid Access
      # token for this application, however it reached the tunnel.
      access:
        required: true
        teamName: <your-team-name>
        audTag:
          - <application-audience-tag>
  # cloudflared needs a last rule without a hostname.
  - service: http_status:404
```

```sh
sudo cloudflared service install
sudo systemctl enable --now cloudflared
```

A tunnel managed from the dashboard works the same: give its public hostname
the service `http://127.0.0.1:8091`, and turn on the Access protection in its
origin settings.

### 6. At home, optionally

Give `rdp.example.com` your host's LAN address in the router's or the local
resolver's DNS, so that at home the browser goes straight to nginx's port 443
and does not leave the network. Then turn **Encrypted Client Hello off** in
the Cloudflare zone (SSL/TLS, Edge Certificates). With it on, Chrome reads
Cloudflare's ECH keys from the public DNS and offers them to your nginx,
which cannot read them, and the connection fails with
`ERR_ECH_FALLBACK_CERTIFICATE_INVALID`.

### Things to know

- **A WebSocket cannot follow a sign-in redirect.** When the Access session
  expires, the page still loads from the browser's history, but Connect fails
  with `websocket closed before open`. Reloading the page signs you in again.
  A running session is not cut when the sign-in expires.
- **gnome-remote-desktop's hand-over is a second connection.** A few seconds
  after the first sign-in, grd redirects the browser to the user's session,
  and the page opens a new WebSocket. Both have to pass Access and nginx.
- **Safari and basic authentication.** Safari sends the cached credential on
  the WebSocket only once the password is saved in the Keychain. Tick
  Remember password at the first prompt on the LAN side.
- **The client's address.** `Cf-Connecting-IP` is set by Cloudflare's edge
  and cannot be supplied by a client. nginx passes it on as
  `X-Forwarded-For`, which the proxy believes from `127.0.0.1` alone.
- **Cloudflare's own browser RDP is a different thing.** It ends the RDP
  session at Cloudflare, which then sees the desktop and every key. Here
  Cloudflare carries only TLS records.
