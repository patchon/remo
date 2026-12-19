# Installing remo

This page shows you how to install remo, in a container or as a standalone
program, from preparing the RDP server to running remo as a service.

The [container guide](container.md) walks through the container setup step
by step, and the [configuration guide](configuration.md) describes the
proxy's flags once remo runs.

## Before you start

You need an RDP server up and running, serving you a desktop.

On [gnome](https://www.gnome.org), turn on Remote Login:

1. Open **Settings** → **System** → **Remote Desktop** → **Remote Login**.
2. Turn it on, and set a user name and password of its own.

Those are the credentials remo asks you for. Once the session is up, you sign
in to your own account at GNOME's login screen.

On Windows 11, and Windows 10, turn on Remote Desktop:

1. Open **Settings** → **System** → **Remote Desktop**, and turn it on.
2. Connect with the account's user name and password. A Microsoft account
   uses its email address and password; a PIN does not work over Remote
   Desktop.
3. Add any user who is not an administrator under **Remote Desktop users**.

On Windows Server, open **Server Manager** → **Local Server**, click
**Remote Desktop**, and allow remote connections to this computer, with
Network Level Authentication kept on. Then add users as on Windows 11.

Windows makes itself a self-signed certificate, as gnome-remote-desktop does,
so remo needs its pin. [Get the server's pin](#get-the-servers-pin) says how
to read it off a first connection. Every server listens on port 3389 unless
it was told otherwise.

You can run remo in a container or as a standalone program. A container-based
setup is recommended for most people, since it doesn't require anything but a
container runtime.

If you put remo on the internet, put a gateway in front of it, a reverse
proxy that signs users in before anything reaches remo, since remo itself
doesn't sign anybody in. The
[step-by-step guide to deploying with cloudflare and nginx](example-deployment-nginx-cloudflare.md)
shows one way.

No matter how you run it, you will need to do the [next step](#choose-how-the-browser-checks-the-rdp-server),
and, if other machines will open remo, [open its port](#open-the-port).

## Choose how the browser checks the RDP server

There are two certificates involved:

1. One is remo-proxy's own HTTPS certificate, which your browser checks when
   it opens remo's address; the container and the standalone setup below make
   one for you.
2. The other is the RDP server's: remo-client checks it itself, inside the
   encrypted connection, so nothing between your browser and the server can
   pose as the server.

This step is about the second. The proxy tells remo-client how to check, from
its flags. Choose one:

| The RDP server's certificate | What to give remo | The catch |
|---|---|---|
| Self-signed, as gnome-remote-desktop's is | its pin: `--server-pin sha256//AbC...=`, or `REMO_SERVER_PIN` in the container | The pin changes when the server makes a new key; take it again then. |
| Issued by a public certificate authority (CA) | nothing: the system's trust store is the default | Connect by a name the certificate carries. A name that resolves to a private address needs `--allow-cidr` rather than `--allow`. |
| Issued by your own CA | `--server-ca /etc/remo/ca.pem` | The same as a public CA. |
| Not checked at all, for a test on a network you trust | `--insecure-server-tls` | A man in the middle still cannot complete your sign-in, but it gets your user name and a response to your password it can try to crack offline. Every session says so, in the proxy's log and in remo-client's Logs. |

The container's variables take a pin only. For a CA or no check, give
`remo-proxy`'s own flags as the container's arguments (see the
[container guide](container.md)), which replace its variables, the HTTPS
certificate included, or run remo standalone.

The system's trust store is `SSL_CERT_FILE` or `SSL_CERT_DIR` when either is
set, else the system's PEM bundle, read again for every session.

### Get the server's pin

A pin is the SHA-256 of the server's public key ([RFC 7469](https://datatracker.ietf.org/doc/html/rfc7469)).
Given a pin, remo-client accepts the server only with that key, whatever the
certificate's name and dates say, and with a pin given no other key is
accepted. On the computer that runs gnome-remote-desktop:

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
> For Desktop Sharing instead of Remote Login, leave out both `sudo`s and
> `--system`. For any other server, give the certificate's file to the first
> `openssl` in place of the `grdctl` part:
> `openssl x509 -pubkey -noout -in cert.pem | ...`.

> [!TIP]
> You can also start remo with any pin, such as the example above, connect
> once, and read the real pin in remo-client's Logs: the refusal names it.
> Then start remo again with that pin.

## Open the port

Both setups below listen on port 8443 on every interface, for browsers on
other machines. If you only open remo on the machine it runs on, or behind a
gateway on the same machine, skip this: nothing from outside needs in, and
remo reaches the RDP server on `127.0.0.1` without the firewall. Otherwise,
let port 8443 in; on Fedora Server, or another system with firewalld:

```bash
$ > sudo firewall-cmd --permanent --add-port=8443/tcp && sudo firewall-cmd --reload
```

> [!TIP]
> On Fedora Workstation you can skip this: its firewall already allows ports
> above 1024.

## Container

You need podman (or another container runtime) on an x86_64 machine, which is
what the image is built for, and the RDP server above.
With your pin in place, start it like so:

```bash
$ > podman run -d --name remo --network host -v remo:/var/lib/remo:Z \
      -e REMO_TARGET=127.0.0.1                                       \
      -e REMO_SERVER_PIN='sha256//AbC...='                           \
      ghcr.io/patchon/remo
```

Then open `https://<this machine's name or address>:8443`. At its first
start, remo makes itself a self-signed HTTPS certificate, naming the
machine's name and addresses, and keeps it in the `remo` volume; the browser
asks once whether to trust it. Connect to `<rdp-user>@127.0.0.1`, with the
user name and password from [before you start](#before-you-start):
`127.0.0.1` is the server as remo reaches it, and the only one it lets
through.

The [container guide](container.md) has the rest: every variable, starting
remo at boot with a systemd unit the image writes itself, keeping the image
up to date, your own certificate, and giving `remo-proxy`'s flags directly.

## Standalone

### Prerequisites

| Tool | Needed for |
|---|---|
| Rust 1.99 or newer: `cargo`, `rustc` | Everything. Fedora 44 and 45 package a new enough one; elsewhere rustup works. |
| The `wasm32-unknown-unknown` standard library | remo-client. `rust-std-static-wasm32-unknown-unknown` on Fedora, or `rustup target add wasm32-unknown-unknown`. |
| [wasm-pack](https://crates.io/crates/wasm-pack) 0.15 | remo-client. The Makefile finds it in `~/.cargo/bin` on its own. |
| A clang that targets wasm32 | ring's C code in remo-client. Fedora's `clang` can; on macOS, `brew install llvm`, which the Makefile finds. |
| `gcc`, `lld` | The C code in the proxy's TLS library, and linking on x86_64 Linux |
| `git`, `make` | Fetching and building |
| `openssl` | The pin and the HTTPS certificate below |

The machine that runs remo needs none of them but `openssl`, for the HTTPS
certificate in step 3: the binary carries remo-client inside it, and
runs on any Linux of the same architecture with the glibc it was built
against or newer.

### 1. Install the tools

```bash
# On Fedora 44 or 45
$ > sudo dnf install git make gcc gcc-c++ clang lld openssl cargo \
                     rustc rust-std-static-wasm32-unknown-unknown

$ > cargo install --locked wasm-pack --version 0.15.0
```

### 2. Build and install

```bash
# Fetch the source
$ > git clone https://github.com/patchon/remo.git && cd remo

# Check the compiler and linker the build needs
$ > make preflight

# Build remo-client and the proxy
$ > make all

# Install the proxy
$ > sudo install -m 0755 target/release/remo-proxy /usr/local/bin/remo-proxy
```

> [!NOTE]
> `make install` puts it in `~/.cargo/bin` instead (`$CARGO_HOME/bin` when
> that is set), or in `<dir>/bin` with `INSTALL_ROOT=<dir>`.
>
> Build through the Makefile rather than with a bare
> `cargo build -p remo-proxy`, which fails on a clean tree: the Makefile is what
> puts remo-client's files where the build embeds them.

### 3. An HTTPS certificate

The browser client needs a secure origin, so remo-proxy serves HTTPS. A
self-signed certificate naming this machine:

```bash
# A directory for it
$ > sudo mkdir -p /etc/remo

# The names it carries: this machine's name, localhost and its addresses
$ > sans="DNS:$(hostname),DNS:localhost,IP:127.0.0.1$(for ip in $(hostname -I);do
                                                        printf ',IP:%s' "$ip";
                                                      done)"

# The certificate and its key
$ > sudo openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 825  \
    -keyout /etc/remo/tls.key -out /etc/remo/tls.crt -subj /CN=remo                      \
    -addext "subjectAltName=$sans"
```

> [!TIP]
> If you have your own certificate, put it and its key in `/etc/remo/` as
> `tls.crt` and `tls.key`, or point `--tls-cert` and `--tls-key` at them.

### 4. Run it as a service

The unit hands the certificate to the proxy through systemd's credentials, so
the proxy runs as an unprivileged user of its own that cannot read `/etc/remo`
itself.
Create the unit file, with your pin in place of the example:

```ini
# /etc/systemd/system/remo-proxy.service
[Unit]
Description=remo-proxy, RDP in the browser
Wants=network-online.target
After=network-online.target gnome-remote-desktop.service

[Service]
ExecStart=/usr/local/bin/remo-proxy \
    --listen 0.0.0.0:8443 \
    --tls-cert %d/tls.crt \
    --tls-key %d/tls.key \
    --allow 127.0.0.1:3389 \
    --server-pin sha256//AbC...=
LoadCredential=tls.crt:/etc/remo/tls.crt
LoadCredential=tls.key:/etc/remo/tls.key
Environment=RUST_LOG=info
Restart=on-failure
RestartSec=5s

# The proxy needs no state and no privileges.
DynamicUser=yes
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

Then start it:

```bash
# Reload systemd to pick up the unit file
$ > sudo systemctl daemon-reload

# Start remo now and at every boot
$ > sudo systemctl enable --now remo-proxy

# Follow its log
$ > journalctl -u remo-proxy -f
```

Open `https://<this machine's name or address>:8443`, accept the certificate
warning once, and connect to `<rdp-user>@127.0.0.1`.

> [!TIP]
> To try it in a terminal before installing the unit, run the same `remo-proxy`
> line with a certificate you can read, made with the command in step 3
> into your own directory.

For an RDP server on another machine, give its address and port to `--allow`
and its pin to `--server-pin`. The [configuration guide](configuration.md)
lists the other flags.
