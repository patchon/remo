# Example deployment: Cloudflare and nginx

This page is a complete, step-by-step guide to setting up remo behind
Cloudflare and nginx, so that you can reach your desktop from anywhere,
signed in with your Google account. It is one way of putting remo behind a
gateway; the [proxy reference](proxy.md#behind-an-auth-gateway) says what
any gateway has to do.

With this setup, you can reach your desktop in two ways:

- From anywhere, through Cloudflare. You sign in with Google before
  anything reaches your computer, and no port is open on your router.
- From your own network, where the same name goes straight to nginx,
  with basic authentication.

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'textColor': '#1f2328', 'edgeLabelBackground': '#f6f8fa', 'titleColor': '#8c959f'}}}%%
flowchart TB
    remote(["<b>Browser, anywhere</b>"])
    lan(["<b>Browser on<br/>your network</b>"])
    edge("<b>Cloudflare</b><br/>TLS for rdp.example.com<br/>Access: sign-in with<br/>your identity provider")

    subgraph host ["The remote computer"]
        cfd("<b>cloudflared</b><br/>dials out, so<br/>no port is open<br/>checks the Access token")
        ngt("<b>nginx</b><br/>127.0.0.1:8091<br/>plain HTTP on loopback")
        ngl("<b>nginx</b><br/>0.0.0.0:443, TLS<br/>basic auth<br/>your network only")
        proxy("<b>remo container</b><br/>127.0.0.1:8081")
        grd[("<b>GNOME Remote Desktop</b><br/>127.0.0.1:3389")]
    end

    remote -- "HTTPS and WebSocket" --> edge
    edge -- "tunnel" --> cfd
    cfd --> ngt
    lan -- "HTTPS and WebSocket<br/>local DNS answer" ----> ngl
    ngt --> proxy
    ngl --> proxy
    proxy -- "TCP" --> grd

    classDef client fill:#e8f1fd,stroke:#5271ff,stroke-width:2px,color:#1f2328
    classDef cloudflare fill:#fef6e6,stroke:#bf8700,stroke-width:2px,color:#1f2328
    classDef nginx fill:#f6f8fa,stroke:#59636e,stroke-width:2px,color:#1f2328
    classDef proxy fill:#fff0e6,stroke:#ff7d06,stroke-width:2px,color:#1f2328
    classDef server fill:#dafbe1,stroke:#1a7f37,stroke-width:2px,color:#1f2328
    class remote,lan client
    class edge,cfd cloudflare
    class ngt,ngl nginx
    class proxy proxy
    class grd server
    style host fill:none,stroke:#8c959f,stroke-width:1px,stroke-dasharray:6 4,color:#8c959f
    linkStyle default stroke-width:2px
```

Each part has one job:

| Part | Listens on | Its job |
|---|---|---|
| Cloudflare and Access | `rdp.example.com:443` | The public HTTPS certificate. Signs you in before any request reaches your computer. |
| cloudflared | nothing, it dials out | Carries requests down the tunnel, and refuses any request without a valid Access token for this application. |
| nginx, tunnel side | `127.0.0.1:8091` | Fixes the `Host` header, passes on your address, and limits the connections each client may open. |
| nginx, your network | `0.0.0.0:443` | The same, plus HTTPS, basic authentication and a list of the local addresses it lets in. |
| remo container | `127.0.0.1:8081` | Serves the page, checks the origin, the target and the first bytes of RDP, tells the browser how to check the server, and relays the session. |
| GNOME Remote Desktop | `127.0.0.1:3389` | The remote desktop. The browser's encryption ends here. |

> [!IMPORTANT]
> Every part in between carries your session as the browser's encrypted
> records, which only GNOME Remote Desktop can read.

> [!NOTE]
> The names and addresses on this page are examples. Replace
> `rdp.example.com`, the ports and `192.168.0.0/24` with your own.

You will need:

- a domain whose DNS is managed by [Cloudflare](https://dash.cloudflare.com/),
- a Google account, for signing in, and
- the computer you connect to: an x86_64 computer running GNOME, here
  Fedora 44 or 45, which comes with podman.

## 1. Set up GNOME Remote Desktop

Run GNOME Remote Desktop in system mode. It shows the login screen first, and
then hands the connection over to your own session:

```bash
# Turn on Remote Login
$ > sudo grdctl --system rdp enable

# Set the user name and password that remo asks for
$ > sudo grdctl --system rdp set-credentials <rdp-user> <rdp-password>

# Start it now and at every boot
$ > sudo systemctl enable --now gnome-remote-desktop.service

# Show its settings, including the certificate it uses
$ > sudo grdctl --system status
```

A few things to know about it:

- The user name and password belong to GNOME Remote Desktop, not to an
  account on the computer. They take you to the login screen, where you sign
  in with your real account.
- GNOME Remote Desktop makes itself a self-signed certificate. Take its pin
  as the container guide shows in [find the server's pin](container.md#2-find-the-servers-pin).
- Keep port 3389 closed in the computer's firewall. The proxy reaches
  GNOME Remote Desktop on the computer itself.

## 2. Run remo in a container

This guide runs remo from its container image, started by systemd through a
Quadlet file, as in the [container guide](container.md). Two things differ
from that guide:

- The Quadlet file is written by hand rather than by the image, because
  behind a gateway the proxy needs flags that the image's variables do not
  cover. The file gives them to the proxy in `Exec=`.
- It is a system service, in `/etc/containers/systemd/`, like nginx and
  cloudflared, rather than a service of your own user.

Create the file, with your own name in `--allowed-origin` and your pin in
place of the example:

```ini
# /etc/containers/systemd/remo.container
[Unit]
Description=remo, RDP in the browser
After=gnome-remote-desktop.service

[Container]
ContainerName=remo
Image=ghcr.io/patchon/remo:latest
Network=host
Exec=--listen 127.0.0.1:8081                     \
     --allow 127.0.0.1:3389                      \
     --server-pin sha256//AbC...=                \
     --allowed-origin https://rdp.example.com    \
     --trusted-proxy 127.0.0.1                   \
     --max-sessions 4                            \
     --max-sessions-per-client 3                 \
     --keepalive-interval 30                     \
     --idle-timeout 14400
Environment=RUST_LOG=info
AutoUpdate=registry

# The proxy needs no privileges and writes nothing.
NoNewPrivileges=true
DropCapability=all
ReadOnly=true

[Service]
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
```

Then start it:

```bash
# Have systemd turn the Quadlet file into a service
$ > sudo systemctl daemon-reload

# Start remo; from now on it also starts at every boot
$ > sudo systemctl start remo

# Follow its log
$ > journalctl -u remo -f

# Keep the image up to date, checked every day
$ > sudo systemctl enable --now podman-auto-update.timer
```

The proxy runs without privileges and on a read-only file system, and only
programs on the same computer can reach it.

These are the flags that matter for this setup:

| Flag | Why |
|---|---|
| `--listen 127.0.0.1:8081` | Only nginx can reach the proxy. |
| `--allowed-origin https://rdp.example.com` | Only the page from your own name may open a session. |
| `--trusted-proxy 127.0.0.1` | The proxy believes nginx's `X-Forwarded-For`, so its log names the person and not nginx. |
| `--max-sessions 4`, `--max-sessions-per-client 3` | A home has few users, and one address holds at most three sessions, so a reconnecting tab cannot take every slot. |
| `--keepalive-interval 30` | Cloudflare closes a WebSocket that has been silent for about 100 seconds, and a still desktop can be that quiet. |
| `--idle-timeout 14400` | With the keepalive keeping the path open, a session ends after four hours with no data at all. |

> [!TIP]
> To run the proxy without a container, install it as the
> [installation guide](install.md#standalone) shows, and give it the same flags in its
> systemd unit.

## 3. Get a certificate for your own network

On your own network, the browser talks to nginx directly, so nginx needs a
certificate for `rdp.example.com`. Let's Encrypt can issue one through
Cloudflare's DNS, so no port 80 has to be open.

> [!TIP]
> If you only want to reach your desktop through Cloudflare, skip this step
> and leave out the second `server` block in the next one.

First, [create a Cloudflare API token](https://dash.cloudflare.com/profile/api-tokens)
with the **Edit zone DNS** template, limited to your zone. Then, on the
computer:

```bash
# On Fedora, certbot and its Cloudflare plugin
$ > sudo dnf install certbot python3-certbot-dns-cloudflare

# Store the API token where only root can read it
$ > sudo mkdir -p /etc/letsencrypt
$ > sudo install -m 600 /dev/null /etc/letsencrypt/cloudflare.ini
$ > echo 'dns_cloudflare_api_token = <your-api-token>' | sudo tee /etc/letsencrypt/cloudflare.ini > /dev/null

# Ask Let's Encrypt for the certificate
$ > sudo certbot certonly --authenticator dns-cloudflare                               \
                          --dns-cloudflare-credentials /etc/letsencrypt/cloudflare.ini \
                          -d rdp.example.com
```

The [certbot-dns-cloudflare documentation](https://certbot-dns-cloudflare.readthedocs.io/)
has more on the plugin and its token.

## 4. Set up nginx

One file holds both sides: the tunnel's and your own network's. The proxy
sends its own `Content-Security-Policy`, `X-Content-Type-Options` and
`Cache-Control` headers, so nginx only adds HSTS and a referrer policy.

> [!WARNING]
> Do not add a `Permissions-Policy` that denies `fullscreen`,
> `window-management` or the clipboard. The page uses all three. It also uses
> `camera`, `microphone` and `usb`, to share those with the remote desktop.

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

Then create the user for your own network's basic authentication, and load
the configuration:

```bash
# On Fedora, htpasswd comes with httpd-tools
$ > sudo dnf install httpd-tools

# Create the user, and choose a password when asked
$ > sudo htpasswd -B -c /etc/nginx/remo.htpasswd <user>

# Check the configuration, and load it
$ > sudo nginx -t && sudo systemctl reload nginx
```

## 5. Sign in with Google

Cloudflare Access signs you in with an identity provider before any request
reaches your computer. This step sets up Google as that provider. Cloudflare's
own guide is [Google as an identity provider](https://developers.cloudflare.com/cloudflare-one/identity/idp-integration/google/).

### 5.1 Find your team name

In the [Cloudflare dashboard](https://dash.cloudflare.com/), open
**Zero Trust**. The first time, it asks you to choose a team name and a plan;
the free plan is enough. Your team name is under **Zero Trust** →
**Settings** → **Team name and domain**, as the first part of
`<team>.cloudflareaccess.com`.

### 5.2 Create an OAuth client in Google Cloud

1. In the [Google Cloud console](https://console.cloud.google.com/), create a
   new project, for example `remo`.
2. Go to **APIs & Services** → **Credentials**, select
   **Configure consent screen**, then **Get started**.
3. Fill in the consent screen:
   - **App name**: for example `remo`.
   - **User support email** and **Contact information**: your email address.
   - **Audience**: **External**.
4. Accept Google's user data policy, select **Continue**, then **Create**.
5. Select **Create OAuth client**, and choose **Web application** as the
   application type.
6. Under **Authorized JavaScript origins**, add
   `https://<team>.cloudflareaccess.com`.
7. Under **Authorized redirect URIs**, add
   `https://<team>.cloudflareaccess.com/cdn-cgi/access/callback`.
8. Select **Create**, and copy the **Client ID** and the **Client secret**.

> [!NOTE]
> While the app's publishing status is **Testing**, only the Google accounts
> listed under **Audience** → **Test users** can sign in. Add your own there,
> or publish the app. With only the basic sign-in scopes, Google does not
> need to review it.

### 5.3 Add Google to Cloudflare

1. In the Cloudflare dashboard, go to **Zero Trust** → **Integrations** →
   **Identity providers**.
2. Select **Add new identity provider**, then **Google**.
3. Paste the **Client ID** into **App ID**, and the **Client secret** into
   **Client secret**.
4. Select **Save**, then **Test** next to Google to check that you can sign
   in.

## 6. Protect it with Cloudflare Access

Next, tell Cloudflare that `rdp.example.com` needs a sign-in, and who may
use it. Cloudflare's own guide is
[Add a self-hosted public application](https://developers.cloudflare.com/cloudflare-one/applications/configure-apps/self-hosted-public-app/).

1. In the Cloudflare dashboard, go to **Zero Trust** → **Access controls** →
   **Applications**, and select **Create new application**.
2. Choose **Self-hosted and private**, then **Add public hostname**, and
   enter `rdp.example.com`.
3. Add a policy that allows the email addresses, or the group, that may use
   it.
4. Under the identity providers, choose **Google**. If it is the only one,
   turn on **Apply instant authentication**, so you go straight to Google's
   sign-in.
5. Choose a **Session duration**. A working day suits most people, for
   example 24 hours.
6. Select **Create**.

Then select **Edit** for the application and, under **Additional settings**,
copy the **Application Audience (AUD) Tag**. cloudflared needs it, and your
team name, in the next step.

## 7. Connect it with a Cloudflare Tunnel

A tunnel lets Cloudflare reach your computer without any open port: cloudflared
on the computer dials out to Cloudflare and carries the requests back. First,
install cloudflared from
[Cloudflare's package repository](https://pkg.cloudflare.com/):

```bash
# Add Cloudflare's repository, and install cloudflared
$ > curl -fsSL https://pkg.cloudflare.com/cloudflared.repo | sudo tee /etc/yum.repos.d/cloudflared.repo
$ > sudo dnf install cloudflared
```

Then create the tunnel:

```bash
# Allow this computer to manage tunnels for your zone
$ > cloudflared tunnel login

# Create the tunnel; this writes ~/.cloudflared/<TUNNEL-ID>.json
$ > cloudflared tunnel create remo

# Point rdp.example.com at the tunnel
$ > cloudflared tunnel route dns remo rdp.example.com

# Move the tunnel's credentials where the service can read them
$ > sudo mkdir -p /etc/cloudflared
$ > sudo mv ~/.cloudflared/<TUNNEL-ID>.json /etc/cloudflared/
```

Create the tunnel's configuration, with your tunnel's ID, team name and
audience tag:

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

Then install and start it as a service:

```bash
# Install cloudflared as a system service
$ > sudo cloudflared service install

# Start it now and at every boot
$ > sudo systemctl enable --now cloudflared
```

Cloudflare's own guide is
[Create a locally-managed tunnel](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/do-more-with-tunnels/local-management/create-local-tunnel/).

> [!TIP]
> A tunnel managed from the dashboard works the same way. Give its public
> hostname the service `http://127.0.0.1:8091`, and turn on Access
> protection in its origin settings.

You can now open `https://rdp.example.com` from anywhere, sign in with
Google, and connect to `<rdp-user>@127.0.0.1`.

## 8. Optional: reach it directly at home

At home, the browser can go straight to nginx and never leave your network:

1. In your router's or local resolver's DNS, point `rdp.example.com` at your
   computer's local address.
2. In the Cloudflare dashboard, turn
   [Encrypted Client Hello](https://developers.cloudflare.com/ssl/edge-certificates/ech/)
   off for the zone, under **SSL/TLS** → **Edge Certificates**.

> [!NOTE]
> With Encrypted Client Hello on, Chrome reads Cloudflare's keys for it from
> the public DNS and offers them to your nginx, which cannot read them. The
> connection then fails with `ERR_ECH_FALLBACK_CERTIFICATE_INVALID`.

## Things to know

### When your sign-in expires

A WebSocket cannot follow a sign-in redirect, so remo-client asks the
proxy's address itself when a connection fails, and tells an expired Access
sign-in from a network that is down:

- A running session is not cut when the sign-in expires.
- If the session drops later and has to reconnect, the page says you seem to
  be signed out of your sign-in provider. Press **Sign in again**, sign in
  in the window that opens, and the session comes back by itself.
- If you press **Connect** with the sign-in expired, the start page says the
  same.
  Reload the page to sign in again, then connect.

### The hand-over to your session is a second connection

A few seconds after the first sign-in, GNOME Remote Desktop redirects the
browser to your own session, and the page opens a new WebSocket. Both
connections pass Access and nginx.

### Safari needs the basic authentication password saved

Safari only sends the remembered credential on the WebSocket once the
password is saved in the Keychain. Tick **Remember password** at the first
prompt on your own network.

### Your address cannot be faked

Cloudflare's edge sets `Cf-Connecting-IP`, and a client cannot supply it.
nginx passes it on as `X-Forwarded-For`, which the proxy only believes from
`127.0.0.1`.

### Cloudflare's own browser RDP is something else

Cloudflare's own browser RDP ends the RDP session at Cloudflare, which then
sees your desktop and every key you type. In this setup, Cloudflare only
carries encrypted records it cannot read.
