# Crux Buddies

A cartoon bouldering game for Linux. Climb solo, share a couch in split screen, or play over your
local network with up to 8 climbers. Written in Rust, with every shape and sound made in code.

![A climber near the top of a skyscraper route](docs/skyscraper.png)

## Install

    curl -fsSL https://raw.githubusercontent.com/Maxogravo/crux-buddies/main/install.sh | sh

Then run `crux-buddies`. It goes in `~/.local/bin`, needs no root, and works on 64-bit Intel/AMD and ARM.

When a newer version is out, the game offers to download it and restart. To find out, it asks GitHub for the
latest release each time it starts. Running the command above again also updates.

You can [read the script](install.sh) first, or download a build from
[Releases](https://github.com/Maxogravo/crux-buddies/releases).

To uninstall, delete `~/.local/bin/crux-buddies` and, for your saved climbers, `~/.config/crux-buddies`.

## Maps

- **Practice Gym:** twelve fixed problems, V1 to V12.
- **Snowy Mountain, Desert Canyon, Skyscraper, Jungle Waterfall:** pick a grade from V0 to V12 and a length
  (6, 9, 15 or 22 m), and the game sets a new random route. A bot climbs each one first, so every
  route can be sent.

| ![Mid-leap in the desert](docs/leap.png) | ![A 22 m jungle wall](docs/jungle.png) |
|---|---|

## How to climb

Drag a limb to a rock of the route's colour, and get both hands on TOP. Moving drains grip. Pausing with your
weight over both feet wins it back, quickly on jugs and slowly on crimps. Run out, and you fall.

With the left-hand keys, tap to lift a limb, move the mouse, then click. With the right-hand keys or a gamepad,
hold, aim, and let go.

|                      | Mouse / touch            | Keyboard left | Keyboard right | Gamepad     |
|----------------------|--------------------------|---------------|----------------|-------------|
| Walk                 | hold on mats             | A D           | arrows         | left stick  |
| Start / jump / leap  | tap a start hold, button | Space         | Enter          | A           |
| Hands                | drag                     | Q E           | U I            | LB RB       |
| Feet                 | drag                     | A D           | J K            | LT RT       |
| Aim                  | drag                     | mouse         | arrows         | left stick  |
| Let go               | button                   | S             | L              | B           |
| Chalk / cheer        | button                   | C             | O              | Y           |
| Zoom                 |                          | + -           | + -            | right stick |

Esc or Start pauses, and F11 is full screen.

- **Leap** for a rock that's out of reach. Time slows down: drag to aim and let go (or press the key again),
  which costs grip. Then drag a hand to a rock and let go before you drop.
- **Chalk** adds 8% grip a dab, up to three dabs. It all wears off a minute after the last one.
- **Cheer** from the mats to give nearby climbers more grip. It's the same key as chalk.

## Play together

**On the couch:** during a game, press A on a gamepad, or Enter for a second keyboard player. Up to four can
share a screen. Leave with Select or Backspace.

**On your network:** one computer picks *Co-op > Host*, the others pick *Co-op > Join*. If the game isn't listed,
type the IP shown on the host's pause screen. The host's firewall must allow UDP port 47777, and everyone
needs the same version.

## Your profile

Click your avatar in the top right of the menu to change your name, bio and character, and to see your career:
every climb you've finished, with its time, level, length and setting. Each couch seat has its own profile.

## Command line

    crux-buddies --server --map 2 --grade 5   # host on the network without a window
    crux-buddies --demo 4                     # watch computer climbers
    crux-buddies --help

## Build it yourself

You need [Rust](https://rustup.rs) 1.89 or newer. On Debian or Ubuntu, also
`sudo apt install build-essential pkg-config libasound2-dev libudev-dev`.

    git clone https://github.com/Maxogravo/crux-buddies
    cd crux-buddies
    cargo run --release

`cargo test` runs the tests, which include climbing every gym problem.

| File | What's in it |
|---|---|
| `src/main.rs` | menus and game loop |
| `src/map.rs`, `src/setter.rs` | maps, gym problems, random routes |
| `src/sim.rs` | rules and body physics |
| `src/bot.rs` | route solver |
| `src/net.rs` | network play |
| `src/draw.rs`, `src/scenery.rs`, `src/audio.rs` | art and sound |
| `src/input.rs` | controls |
| `src/update.rs` | finding and installing new versions |
| `src/profile.rs`, `src/career.rs` | saved climbers and their finished climbs |

## License

The code is under the [MIT License](LICENSE). The font is Quicksand, under the SIL Open Font License (see `assets/Quicksand-LICENSE.txt`).
