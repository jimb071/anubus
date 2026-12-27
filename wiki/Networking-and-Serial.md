# Networking and Serial

Anubus can connect an emulated Mac to the outside world in three ways: **Ethernet** through a built-in NAT (the Mac reaches your computer and the internet over TCP/IP, with nothing to install on your computer), **LocalTalk** between several Anubus windows on the same computer (AppleTalk over a virtual cable), and the Mac's **serial ports** carried to TCP sockets, serial devices or named pipes on your computer. This page explains what each machine supports, the settings, how to set up the Mac's side, and what has and has not been tested.

## At a glance

| Machine | Ethernet (NAT) | LocalTalk between instances | Serial ports to the host |
|---|---|---|---|
| Macintosh 128K, 512K, Plus, SE, SE FDHD, Classic | No | Yes | Yes |
| SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III | No | Yes | Yes |
| Quadra 700 | No | Yes | Yes |
| Quadra 900, 950 | No | Yes (through the SCC IOP; not yet tested) | Yes (not yet tested) |
| Centris 610, 650; Quadra 610, 650, 800 | **Yes** (built-in Sonic) | Yes | Yes (not yet tested on these models) |
| LC 580 / Performa 580CD | No | Yes | Yes |
| Power Macintosh 6100, 7100, 8100, 8500 | No | No | No |
| Power Macintosh G3 (Beige) | **Yes** (built-in BMAC) | No | No |
| Power Macintosh G3 (Blue & White), G4 (PCI Graphics) | Accepted by the setting; not yet tested | No | No |
| Power Macintosh G4 (AGP Graphics, "Sawtooth") | **Yes** (built-in GMAC) | No | No |

"Yes" means the machine's serial chip is connected to these features; which ones have actually been used by a Mac on each model is listed under "What has been checked" in each section below. On the Power Macs the serial ports are not connected to anything in the app, so LocalTalk, the serial links and the virtual printers do not reach them. The NuBus slot menu offers an `ethernet` card, but it is not emulated yet: the Status box says so and the card does nothing.

All the settings are in **F12 > Sound, Network & Input**.

## Ethernet

### Turning it on

1. Open **F12 > Sound, Network & Input**.
2. Tick **Ethernet (Centris 610/650, Quadra 610/650/800, Power Mac G3/G4: built-in, NAT to the host's network)**.
3. Apply, and cold reboot the Mac if it is running.

In a configuration file this is:

```toml
[network]
ethernet = true
```

On a model without Ethernet the setting is kept but only gives a warning: "Ethernet is emulated only on the Wombat board's Macs (the Centris 610 and 650, the Quadra 610, 650 and 800: built-in Sonic), the Power Macintosh G3 (built-in BMAC) and G4 (built-in GMAC)."

On the Sawtooth G4 the Ethernet chip is always in the machine, as on the real one, so AppleTalk set to Ethernet finds it; the setting decides whether it is connected to anything.

### The NAT

Anubus does not bridge the Mac onto your real network. It runs a small private network of its own (like QEMU's "user mode" networking): the Mac talks to Anubus, and Anubus makes ordinary connections from your computer on its behalf. It needs no drivers and no administrator rights.

| | Address |
|---|---|
| The Mac (given by DHCP) | `10.0.2.15` |
| Subnet mask | `255.255.255.0` |
| Router (gateway) | `10.0.2.2` |
| Name server (DNS) | `10.0.2.3` |
| Your computer, as seen from the Mac | `10.0.2.2` (connections to it go to your computer's `127.0.0.1`) |

What works:

- **DHCP**: the Mac gets its address automatically.
- **DNS**: names are looked up through your computer's resolver.
- **TCP**: connections out to any address (web, FTP, telnet, mail...), and to your computer at `10.0.2.2`.
- **UDP** out.
- **Ping** (ICMP echo) to `10.0.2.2` and `10.0.2.3` only.

What does not:

- **No connections into the Mac**: there is no port forwarding, so you cannot run a server in the Mac and reach it from outside. The Mac must be the client.
- Ping to any other host goes unanswered (sending pings needs privileges on your computer).
- No IPv6, no IP fragments.
- **No AppleTalk over Ethernet between machines**: the NAT carries TCP/IP only. AppleTalk set to Ethernet starts without an error, but finds nobody.

**Modern websites:** the web browsers of the time (Internet Explorer 5, Netscape) cannot follow today's HTTPS. Internet Explorer 5 reaching `livepage.apple.com` got "Security failure. The server reply is invalid." when the site redirected it to HTTPS. Plain HTTP sites, and servers on your own computer, work.

### Setting up the Mac

The Mac's side is the usual system setup; nothing is specific to Anubus.

**Mac OS 8 and 9 (Open Transport):**

1. Open **Apple menu > Control Panels > TCP/IP**.
2. Set **Connect via** to the built-in Ethernet.
3. Set **Configure** to **Using DHCP Server**.
4. Close the window and save. The address `10.0.2.15` appears once a lease is taken.

To configure it by hand instead, choose **Manually** and enter the address, mask, router and name server from the table above.

For AppleTalk (optional; it reaches nobody over the NAT), **Control Panels > AppleTalk**, **Connect via** Ethernet. A system whose AppleTalk is set to Ethernet while Ethernet is off says at start-up that it will use the built-in LocalTalk port instead; that message is harmless.

**Mac OS X 10.2:** **System Preferences > Network**, **Built-in Ethernet**, Configure **Using DHCP**.

**MacTCP and System 7 on the Quadra 650/800 and Centris:** use Open Transport (System 7.5 and later) or MacTCP with the addresses above. Not yet tested: MacTCP or Open Transport carrying real traffic on these models (only the Ethernet driver's own start-up and a send and receive through the NAT were checked).

### What has been checked

- **Beige G3, Mac OS 9.2.2:** a DHCP lease, a name looked up through the host, Internet Explorer 5 fetching a page from a server on the host computer and connecting to a real web server.
- **Sawtooth G4, Mac OS 9.2.2:** AppleTalk on Ethernet starting without an error, DHCP at start-up, Internet Explorer 5 fetching a page from a server on the host.
- **Sawtooth G4, Mac OS X 10.2** (in the app's window): "Built-in Ethernet" took a DHCP lease (`10.0.2.15`, router `10.0.2.2`); `ping google.com` resolved the name; `ping 10.0.2.2` answered; `curl` fetched a web page's headers; StuffIt Expander worked on a downloaded file.
- **Blue & White G3 and G4 (PCI Graphics):** under Mac OS 9.2.2, DHCP and Internet Explorer 5 fetching a page from a server on the host; under Mac OS X 10.2, DHCP and the Finder's Connect to Server reaching the host.
- **Quadra 650/800:** the built-in Ethernet sends and receives through the host network (a test of the driver's own calls).

Not yet tested: throughput and multicast filtering.

## LocalTalk between instances

**LocalTalk over UDP** joins several copies of Anubus running on the **same computer** with a virtual LocalTalk cable, so their Macs can use AppleTalk with each other (file sharing, the Chooser, network games that use AppleTalk). It uses the Mac's **printer port**, as a real LocalTalk connector does.

### Turning it on

1. In each Anubus window, open **F12 > Sound, Network & Input** and tick **LocalTalk over UDP (127.0.0.1)**.
2. Start (or cold reboot) the Macs. A message says "LocalTalk on UDP port N".
3. In each Mac, make AppleTalk active (the Chooser's **AppleTalk Active** button, or the AppleTalk control panel set to LocalTalk on the printer port).

Configuration keys (top level of the profile):

| Key | Default | Meaning |
|---|---|---|
| `localtalk` | `false` | The virtual cable is on. |
| `localtalk_port` | `9500` | The first UDP port of the cable. There is no field for it in the window: change it in the configuration file if 9500 to 9507 are taken on your computer. |

### How it works

Each instance takes the first free UDP port of the range `localtalk_port` to `localtalk_port + 7` on `127.0.0.1`, and sends every LocalTalk frame to all the other ports of the range. So up to **eight** instances on one computer find each other with no further setup, as long as they use the same `localtalk_port`. If none of the eight ports is free, the setting is switched off and a warning says "LocalTalk could not open UDP ports ...".

The status strip shows `NET` with the port and the frames sent and received.

Limits:

- **Same computer only.** The cable is on `127.0.0.1`; it does not reach other computers.
- LocalTalk is not part of a save state.
- No bridge to EtherTalk or TCP/IP.

What has been checked: two Classics' LocalTalk drivers on the cable negotiate node numbers with each other (the second moves to another node), over real loopback sockets; on a IIci, the Chooser with LaserWriter 8 lists the virtual LaserWriter over LocalTalk. Not yet tested: an AppleShare server in one Mac listed and mounted in another, or a game over the cable.

The **virtual LaserWriter** also lives on the LocalTalk port; see [Printing](Printing).

## The serial ports

The 68k Macs' two serial ports, the **modem port** and the **printer port**, can each be carried to your computer: to a TCP connection, a real serial port, or a named pipe. The Mac's software sees an ordinary serial port; what it sends goes out, and what comes in arrives at the port.

### Settings

**F12 > Sound, Network & Input** has a **Modem port link** field and a **Printer port link** field. Hover over a field for the forms. Leave it empty for "not connected".

| Link | What it does |
|---|---|
| `listen:PORT` | Waits for a TCP connection on `127.0.0.1` port PORT. One connection at a time; when it ends, another is accepted. |
| `listen:ADDRESS:PORT` | The same on another address of your computer (for example `0.0.0.0` to accept connections from other computers). |
| `tcp:HOST:PORT` | Connects to a TCP server, and tries again a second after the connection ends or fails. |
| `file:PATH` | Opens PATH for reading and writing: a serial device (`file:COM3`, `file:\\.\COM10`, `file:/dev/ttyUSB0`), a named pipe that another program serves (`file:\\.\pipe\NAME`), or a pseudo-terminal or FIFO on Linux. |

In a configuration file:

```toml
[network]
modem_link = "listen:5555"
printer_link = "tcp:192.168.1.20:23"
```

The links are application settings: a change applies to the running Mac at once (no restart), and a link whose text you did not change keeps its connection. A message says what each link is doing, and a warning appears if a link cannot be read.

### How a link behaves

- What the Mac sends goes out. Bytes sent while nothing is connected are lost, as on a real port with no cable.
- What comes in is fed to the Mac at the baud rate the Mac set, as fast as the port can take it, so nothing is lost even if the other end sends faster: in effect the link has flow control.
- **DCD** (carrier) and **CTS** are on while the other end is connected, so a terminal program sees a carrier and a printer driver sees a ready printer.
- A port in use by AppleTalk (LocalTalk on the printer port) is left to LocalTalk.
- A linked printer port is taken from the virtual ImageWriter: its bytes go to the link instead of to [printer capture](Printing). A warning says so.

Not done: the Mac's DTR and RTS lines are not passed on; a real serial device's baud rate is not set from the Mac's (set it on your computer); Anubus does not create a named pipe or pseudo-terminal itself, it opens one another program made.

### Examples

**A terminal on your computer talking to a terminal program in the Mac:**

1. Set **Modem port link** to `listen:5555`.
2. In the Mac, start a terminal program (for example ZTerm) on the modem port.
3. On your computer, connect a raw TCP client to `127.0.0.1` port 5555 (for example `telnet 127.0.0.1 5555`, or PuTTY in "Raw" mode). What you type appears in the Mac, and the other way round.

**The Mac's terminal program as a client of a telnet BBS:** set **Modem port link** to `tcp:HOST:23` (the BBS's address). The connection is opened from your computer; the Mac sees a carrier when it is up. Telnet's own option negotiation is not handled: the Mac sees whatever bytes the server sends.

**A real serial device:** `file:COM3` on Windows, `file:/dev/ttyUSB0` on Linux. Set the device's speed on your computer to match the Mac's.

**Two emulated Macs by serial cable:** in one Anubus window set a port to `listen:5555`, in the other to `tcp:127.0.0.1:5555`. (Not yet tested.)

**A pseudo-terminal on Linux:** `socat -d -d pty,raw,echo=0 pty,raw,echo=0` prints two device names; give one to Anubus as `file:/dev/pts/N` and open the other with a terminal program.

### What has been checked

The links themselves are tested with real sockets: a listening port accepts a client, the carrier comes up, 2,000 bytes go through in order, bytes come back to the client, the carrier drops when it leaves; a connecting port reaches a server and reports one that is not there; a port in AppleTalk mode is left alone.

Not yet tested with a Mac on the other end: a terminal or modem program in the Mac (ZTerm, a BBS over `tcp:`), SLIP or PPP over a link, a real serial device, a named pipe. Anubus has no built-in SLIP/PPP server, so a serial link cannot give the Mac internet access by itself.

## The status strip

The strip under the Mac's screen shows network activity, lit while it happens:

- `NET`: `NET off`; with Ethernet connected (G3 and G4), the data rates up from and down to the Mac; with LocalTalk on, `:PORT txN rxN pN` (the UDP port, frames sent and received, other instances seen); both when both are on.
- `PRN`: printing (`PRN off`, `PRN idle`, `PRN receiving`, `PRN N saved`); see [Printing](Printing).
- `SER A txN`: bytes sent on the SCC's channel A.

See [Display and Video](Display-and-Video) for the rest of the strip.

## See also

- [Printing](Printing): the virtual ImageWriter and LaserWriter on the same ports.
- [Moving Files](Moving-Files): other ways to get files in and out.
- [Configuration Profiles](Configuration-Profiles): the `[network]` keys and the rest of the file.
