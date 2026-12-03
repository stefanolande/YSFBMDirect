# YSFBMDirect

YSFBMDirect is software that lets you access Brandmeister as if it were a YSF reflector.

The goal of this software is to build a YSF repeater that can connect to Brandmeister Talk Groups,
without losing the possibility to connect to other YSF rooms.

By adding YSFBMDirect to your `YSFHosts.txt` file, you can connect to it through WIRES-X.
Then, exit from the WIRES-X mode and simply change the TX DG-ID of your radio to change the DMR Talk Group.

When you make a short transmission just to change the Talk Group, it won't be sent to Brandmeister.
The gateway does not send any part of the transmission that changes the Talk Group, so release the PTT and then talk.
YSFBMDirect will acknowledge the change with a short transmission, showing the Talk Group number as the callsign.

![Network diagram](./images/diagram.svg)

## Requirements

* A pi-star hotspot or repeater (any Raspberry Pi model).
* A Brandmeister account with a hotspot security password. Set it in your Brandmeister SelfCare page.
  YSFBMDirect uses it as `bm_password`.

## Installation

### Automatic installation on pi-star

Go to your pi-star dashboard, Configuration > Expert > SSH Access, then log in with your credentials
(user `pi-star` and password `raspberry` by default).

Paste the following command:

```bash
rpi-rw && curl -fsSL https://raw.githubusercontent.com/stefanolande/YSFBMDirect/master/install.sh | bash -
```

You can edit your configuration file during the installation wizard, or later with:

```bash
rpi-rw && sudo nano /opt/YSFBMDirect/YSFBMDirect.conf
```

Here's a [video](https://www.youtube.com/watch?v=_kqUQTMxKBU) showing the process.

### Upgrade

Run the same installation command again. Your configuration file `/opt/YSFBMDirect/YSFBMDirect.conf` is kept.
The upgrade also replaces an old Python installation.

### Manual installation (expert)

Make the pi-star file system writable:

```bash
rpi-rw
```

Download the binary, the example configuration and the service file. Set your callsign and password in the configuration file.

```bash
sudo mkdir -p /opt/YSFBMDirect
cd /opt/YSFBMDirect
sudo curl -fsSL https://github.com/stefanolande/YSFBMDirect/releases/latest/download/ysfbmdirect-arm -o ysfbmdirect
sudo chmod 755 ysfbmdirect
sudo curl -fsSL https://raw.githubusercontent.com/stefanolande/YSFBMDirect/master/YSFBMDirect.conf.example -o YSFBMDirect.conf
sudo curl -fsSL https://raw.githubusercontent.com/stefanolande/YSFBMDirect/master/ysfbmdirect.service -o ysfbmdirect.service
sudo nano YSFBMDirect.conf
```

Install the service:

```bash
sudo cp ysfbmdirect.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable ysfbmdirect.service
sudo systemctl start ysfbmdirect.service
```

Add YSFBMDirect as a YSF reflector:

```bash
echo "01234;YSF-BM;YSF-BM;127.0.0.1;42002;001" | sudo tee -a /root/YSFHosts.txt
sudo /usr/local/sbin/HostFilesUpdate.sh
```

`01234` is the YSF room code and `YSF-BM` is the room name. You can change both (use a free room number).

`42002` is the port used to communicate with YSFBMDirect. You can change it in the configuration file (`ysf_port`).

The binary reads `YSFBMDirect.conf` from the working directory. You can also give the path of the configuration file as the first argument.

### Build from source

YSFBMDirect is written in Rust (1.98 or later).

```bash
cargo build --release
```

For pi-star (all Raspberry Pi models), build the static ARMv6 binary with [cross](https://github.com/cross-rs/cross):

```bash
cross build --release --target arm-unknown-linux-musleabihf
```

## Configuration

### Connection

The `[CONNECTION]` section of `YSFBMDirect.conf` has these keys:

* `callsign`: your callsign.
* `bm_password`: your Brandmeister hotspot security password.
* `server_ip`: the IP address or host name of the Brandmeister master server.
* `bm_port`: the port of the Brandmeister master server.
* `ysf_port`: the local port for the YSF connection. It must be the same as the port in `YSFHosts.txt`.

`YSFBMDirect.conf.example-italy` is an example configuration with Italian Talk Groups.

### Available Talk Groups

Each line of the section `[DGID-TO-TG]` is in the format `DG-ID: TalkGroup`.
Example: `31: 2231` sets the gateway to Talk Group 2231 when you transmit on DG-ID 31.

You can add as many mappings as you wish, with DG-IDs from 00 to 99.
You cannot repeat DG-IDs, and you cannot assign the same Talk Group to more than one DG-ID.

### Default Talk Group

`default_tg` in the `[TG]` section is the Talk Group at startup.
This Talk Group must also be in `[DGID-TO-TG]`, or YSFBMDirect does not start.

### Back to the default Talk Group

If you set `back_to_default_time: n`, the default Talk Group is set after `n` minutes without a transmission from your radios.

Use `back_to_default_time: 0` to disable this feature. Then the Talk Group stays the same until a user changes it.

### Show the current DG-ID with the callsign

If you set `show_dgid_callsign: true`, the callsign of an incoming transmission includes the current DG-ID, for example `91/N1ABC`.
This helps you remember the Talk Group you are on.

### Silence period before a Talk Group change

If you set `tg_change_silence_period: n` with `n` greater than 0, a user can only change the Talk Group after `n` seconds of silence since the last transmission from your radios.
During this interval, all transmissions go to the current Talk Group, even if the DG-ID is different.

## Logs

The service writes its log to `/var/log/pi-star/YSFBMDirect.log`. To see it:

```bash
tail -f /var/log/pi-star/YSFBMDirect.log
```

## Acknowledgements

* Stefano IS0EIR: Author
* Bruno IS0GQX: Feature advisor and tester
* Luca IS0GVH: Code reviews
* Martino Mori IU4QTF: Fix for the transmission to indicate the Talk Group change

We thank [Jonathan Naylor G4KLX](https://github.com/g4klx) for MMDVMHost and YSFClients.
The YSF coding of YSFBMDirect comes from his work, through the [ysf](https://github.com/stefanolande/ysf) library.

We also thank [Antonio IU5JAE](https://github.com/iu5jae/). His open-source code helped us to make the first version of this project.
