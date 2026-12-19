# Running remo in a container

This page shows you how to run remo in a container, from turning on Remote
Login to starting remo automatically at boot.

The whole of remo ships as one container image, `ghcr.io/patchon/remo`. It
holds the proxy with remo-client built into it, on Red Hat's Universal Base
Image 10, so the machine that runs it needs nothing but a container runtime.

The steps start from a fresh Fedora 44 or 45 install, Workstation or
Server, which comes with podman. They assume the container runs on the same
computer as the remote desktop, which is the usual setup:

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'fontSize': '15px', 'lineColor': '#8c959f', 'textColor': '#1f2328', 'edgeLabelBackground': '#f6f8fa', 'titleColor': '#8c959f'}}}%%
flowchart LR
    browser(["Your browser"])
    subgraph host ["The computer you connect to"]
        direction LR
        remo("remo container")
        grd("gnome-remote-desktop")
        volume[("remo volume<br/>HTTPS certificate")]
    end
    browser -- "HTTPS · port 8443" --> remo
    remo -- "127.0.0.1:3389" --> grd
    remo -.- volume

    classDef client fill:#e8f1fd,stroke:#5271ff,stroke-width:2px,color:#1f2328
    classDef proxy fill:#fff0e6,stroke:#ff7d06,stroke-width:2px,color:#1f2328
    classDef server fill:#dafbe1,stroke:#1a7f37,stroke-width:2px,color:#1f2328
    classDef store fill:#f6f8fa,stroke:#8c959f,stroke-width:1px,color:#1f2328
    class browser client
    class remo proxy
    class grd server
    class volume store
    style host fill:none,stroke:#8c959f,stroke-width:1px,stroke-dasharray:6 4,color:#8c959f
    linkStyle default stroke-width:2px
```

If the container runs on another machine, use the remote desktop's address
wherever the commands below say `127.0.0.1`.

> [!IMPORTANT]
> This setup is meant for your own network. Before you open it up to the
> internet, put a gateway in front of it that signs people in and has a
> proper certificate. The
> [step-by-step guide to deploying with cloudflare and nginx](example-deployment-nginx-cloudflare.md)
> sets one up, and the [proxy reference](proxy.md#behind-an-auth-gateway)
> says what any gateway has to do.

## 1. Turn on Remote Login

On the computer you want to reach, open **Settings** → **System** →
**Remote Desktop** → **Remote Login**. Turn it on, and choose a user name and
password.

You'll enter these in the browser when you connect. After that, you sign in
to your own account at the usual login screen. Remote Login listens on port
3389.

For a Windows computer, turn on Remote Desktop instead, as the installation
guide's [before you start](install.md#before-you-start) shows.

## 2. Find the server's pin

The pin is a fingerprint of the remote desktop's key. With it, the browser
accepts only that exact key, so nothing in between can pretend to be your
computer. On the computer that runs Remote Login:

```bash
$ > sudo openssl x509 -pubkey -noout -in "$(sudo grdctl --system status 2>/dev/null |
                                                 sed -n 's/^[[:space:]]*TLS certificate: //p')" |
         openssl pkey -pubin -outform der |
         openssl dgst -sha256 -binary     |
         base64 | sed 's|^|sha256//|'

# Prints sha256// and 44 characters of base64, for example
sha256//AbC...=
```

> [!NOTE]
> Using Desktop Sharing instead of Remote Login? Leave out both `sudo`s and
> `--system`. For any other server, the installation guide's
> [get the server's pin](install.md#get-the-servers-pin) says how.

The pin only changes if the server makes itself a new key. If it does, run
the command again and give the container the new pin.

## 3. Start the container

Replace the pin in the example with yours:

```bash
$ > podman run -d --name remo --network host -v remo:/var/lib/remo:Z \
      -e REMO_TARGET=127.0.0.1                                       \
      -e REMO_SERVER_PIN='sha256//AbC...='                           \
      ghcr.io/patchon/remo
```

Then open `https://<this computer's name or address>:8443` in a browser, and
connect to `<user>@127.0.0.1` with the user name and password from step 1.
`127.0.0.1` is how the container reaches the remote desktop, and it's the
only address it lets you connect to.

The first time it starts, the container makes itself a self-signed HTTPS
certificate, so your browser asks once whether to trust it. To see the
certificate's file and the names it covers:

```bash
$ > podman logs remo
```

> [!NOTE]
> The certificate is valid for 825 days, the longest Apple's browsers accept.
> A new one is made automatically when the container starts within 30 days
> of it expiring.

## 4. Let other computers reach it

Browsers on other computers reach the container on port 8443. On Fedora
Server, the firewall blocks that port until you allow it:

```bash
$ > sudo firewall-cmd --permanent --add-port=8443/tcp && sudo firewall-cmd --reload
```

> [!TIP]
> On Fedora Workstation you can skip this step: its firewall already allows
> ports above 1024.

## 5. Start it automatically at boot

The image can write its own systemd unit (a Quadlet file) from the same
settings you used in step 3:

```bash
# A directory for your own container units
$ > mkdir -p ~/.config/containers/systemd

# Have the image write the unit, with your settings from step 3
$ > podman run --rm -e REMO_TARGET=127.0.0.1           \
                    -e REMO_SERVER_PIN='sha256//AbC...=' \
                    ghcr.io/patchon/remo quadlet > ~/.config/containers/systemd/remo.container

# Remove the container from step 3, if it is still running
$ > podman rm -f remo

# Load the unit and start the container
$ > systemctl --user daemon-reload && systemctl --user start remo

# Start it at boot, before anyone logs in
$ > loginctl enable-linger "$USER"
```

### Keep it up to date

The unit lets podman update the image for you: `podman auto-update` pulls a
newer image when there is one, and restarts the container. To check for
updates every day:

```bash
$ > systemctl --user enable --now podman-auto-update.timer
```

## Settings

| Variable | Default | What it is |
|---|---|---|
| `REMO_TARGET` | (required) | The remote desktop, as `host` or `host:port` (port 3389 by default), with an IPv6 address in brackets. It is the only server the browser can reach through the container. A name is looked up when the container starts, so a name on your own network works too; if its address changes, restart the container. |
| `REMO_SERVER_PIN` | (required) | The server's pin from step 2. While a server changes its key, give both pins, separated by commas. |
| `REMO_LISTEN` | `0.0.0.0:8443` | The address and port the container listens on. |
| `REMO_HOSTNAMES` | this computer's name and addresses | The names the HTTPS certificate covers, separated by commas. Set it if your browser reaches the container by a name the computer does not know as its own. |

### Use your own HTTPS certificate

With the container running, copy in your certificate and its key:

```bash
# Copy the certificate and its key into the volume
$ > podman cp my-certificate.crt remo:/var/lib/remo/tls.crt
$ > podman cp my-certificate.key remo:/var/lib/remo/tls.key

# Stop the container from ever replacing them
$ > podman exec remo rm -f /var/lib/remo/tls.made-by-remo

# Restart to use them
$ > podman restart remo
```

> [!TIP]
> If you started it at boot (step 5), restart it with
> `systemctl --user restart remo` instead.

To go back to a self-signed certificate, delete all three files and restart:

```bash
$ > podman exec remo rm -f /var/lib/remo/tls.crt /var/lib/remo/tls.key /var/lib/remo/tls.made-by-remo
$ > podman restart remo
```

### Pass flags to the proxy directly

The variables cover a server you trust by its pin. For anything else, such as
checking the server against a certificate authority, put `remo-proxy`'s own
flags after the image name. They replace all of the variables, the HTTPS
certificate included, so give everything the proxy needs:

```bash
# List every flag
$ > podman run --rm ghcr.io/patchon/remo --help
```

## Build the image yourself

You need `git` and `make` besides podman. The published image is built for
x86_64; `make image` builds for the machine it runs on.

```bash
# On Fedora, podman is already there
$ > sudo dnf install git make

# Fetch the source
$ > git clone https://github.com/patchon/remo.git && cd remo

# Build the image from the commit you are on
$ > make image
```

The build has the same name as the published image, `ghcr.io/patchon/remo`,
tagged `latest` and with its commit, so step 3 runs it as it stands. No Red
Hat account is needed.

> [!NOTE]
> With automatic updates on (step 5), `podman auto-update` replaces your
> build with the published image.
