# Running remo in a container

The proxy, its page and the browser's client ship as one image,
`ghcr.io/patchon/remo`, built on Red Hat's Universal Base Image 10. The machine
that runs it needs a container runtime and nothing else. These steps start from
a new Fedora 44 or 45 install, Workstation or Server, which comes with podman.

The minimal setup serves your own network. Putting remo on the internet needs a
gateway in front of it (TLS with a real certificate, a sign-in): see the
proxy's README, "Behind an auth gateway". That part is not covered here.

## 1. Turn on remote login

On the computer you want to reach: Settings → System → Remote Desktop →
Remote Login. Turn it on and choose a user name and password for remote
desktop: they are what remo asks for, and you then sign in to your own account
at the login screen. The computer listens on port 3389.

remo usually runs on that same computer, which is what the commands below
assume. On another machine, use the computer's address where they say
`127.0.0.1`.

## 2. Get the server's pin

On the computer that runs remote login:

```sh
sudo openssl x509 -pubkey -noout -in "$(sudo grdctl --system status 2>/dev/null | sed -n 's/^[[:space:]]*TLS certificate: //p')" \
  | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64 | sed 's|^|sha256//|'
```

It prints one line, `sha256//` and 44 characters. That is the pin: a SHA-256
of the server's public key (RFC 7469). The browser then accepts the server
only when it presents that key, so nothing between them can pose as it, and
remo never needs a restart after a first connection to learn the key. If you
use Desktop Sharing rather than Remote Login, leave out both `sudo`s and
`--system`.

The pin changes only when the server makes itself a new key. Run the command
again then, and start remo with the new pin.

## 3. Start remo

One command, with your pin in place of the example:

```sh
podman run -d --name remo --network host -v remo:/var/lib/remo:Z \
  -e REMO_TARGET=127.0.0.1 \
  -e REMO_SERVER_PIN='sha256//<your pin>' \
  ghcr.io/patchon/remo
```

Then, in a browser on your network, open `https://<this computer's name or
address>:8443`. remo makes itself a certificate at its first start, so the
browser asks once whether to trust it (it lasts 825 days, the most Apple's
browsers accept, and remo makes a new one when it starts within 30 days of
the end); `podman logs remo` names the file and
the names it carries. On the page, Connect to is `<user>@127.0.0.1`, with the
user name and password from step 1: `127.0.0.1` is the server as remo reaches
it, and the only one it lets through.

On Fedora Server, open the port first:

```sh
sudo firewall-cmd --permanent --add-port=8443/tcp && sudo firewall-cmd --reload
```

Fedora Workstation's firewall lets it in already.

## 4. Start it at boot

The image writes its own systemd unit (a Quadlet file) from the same settings:

```sh
mkdir -p ~/.config/containers/systemd
podman run --rm -e REMO_TARGET=127.0.0.1 -e REMO_SERVER_PIN='sha256//…' \
  ghcr.io/patchon/remo quadlet > ~/.config/containers/systemd/remo.container
podman rm -f remo          # the one step 3 started, if it runs
systemctl --user daemon-reload && systemctl --user start remo
loginctl enable-linger "$USER"   # start at boot, before anyone logs in
```

The unit asks podman to keep the image up to date: `podman auto-update` pulls
a newer one and restarts remo, and Fedora's `podman-auto-update.timer` does
that daily once enabled (`systemctl --user enable --now podman-auto-update.timer`).

## Settings

| Variable | Default | What it is |
|---|---|---|
| `REMO_TARGET` | (required) | The RDP server, `host` or `host:port` (3389 by default), an IPv6 address in brackets. The only server remo lets the browser reach. A name is looked up when remo starts and its addresses allowed, so a name on your own network works too; if its address changes, restart remo. |
| `REMO_SERVER_PIN` | (required) | The server's pin from step 2. Several, separated by commas, while a server changes its key. |
| `REMO_LISTEN` | `0.0.0.0:8443` | Where remo listens. |
| `REMO_HOSTNAMES` | this computer's name and addresses | The names the first start's certificate carries, separated by commas, for a name the browser uses that the computer does not know as its own. |

Your own certificate: put it and its key in the volume as `tls.crt` and
`tls.key` (`podman volume inspect remo` shows where the volume lives) and
delete `tls.made-by-remo` there, so remo never replaces them; or delete all
three to have remo make new ones at its next start.

Flags instead of variables: anything after the image name that starts with
`-` goes to `remo-proxy` as given, in place of all of the above;
`podman run --rm ghcr.io/patchon/remo --help` lists them.

## Building the image yourself

From a clone, `make image` builds the commit the clone is at, tagged
`ghcr.io/patchon/remo:<commit>` and `:latest`. Every stage is UBI 10, which
needs no Red Hat account. Without a clone, `podman build -t remo
https://github.com/patchon/remo.git` works too, the page's About then naming no
commit. The image is built for x86_64.

## Possible later

Reading the pin from a running server, rather than from its certificate file
on that machine, would let remo fetch it itself; it is an idea for later, not
built.
