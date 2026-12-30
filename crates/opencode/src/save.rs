//! Saves a file without ever putting the one that is there at risk. OpenCode writes over a file in place, so a full disk
//! or a server that ends in the middle would leave half of it. Here the server gets the new one beside it, and its shell
//! moves that into the place once it is whole.
//!
//! The file keeps its rights and its owner, and a link stays one. Where the server's shell can't do this, or nothing can
//! be made beside the file, it is written in place as OpenCode does it, but only when there is room.

use opencode_kit::client::{self, Server};
use types::agents::Refusal;

use crate::calls::refusal;
use crate::files::{COULD_NOT, shell, write};

/// How a new file is called until it is whole. A name of its own for each, because two windows can save the same file.
const BESIDE: &str = ".projectile-saving-";

const FULL: &str = "there seems to be no room for it on the disk";

/// What came of it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    Done,
    /// The file is as it was, and why.
    Not(String),
    /// Somebody changed it, or made one, right before.
    Changed,
    /// The file may be anything now, and why.
    Unclear(String),
}

/// Prints one word and what belongs to it, a line each. `$1` is the file, `$2` the name beside it, `$3` how large the new one
/// is, and `$4` says `place` when it has to be written in place. `beside` comes with the file itself and the new one, which is
/// empty and has its rights already. Both are written as numbers: `echo` makes other letters out of a backslash in some shells.
const PREPARE: &str = r#"
t=$(printf "$1") || exit 1
if [ -L "$t" ]; then t=$(readlink -f "$t") || exit 1; fi
d=$(dirname "$t")
[ -d "$d" ] || mkdir -p "$d" || { echo; echo no; exit; }
d=$(cd "$d" && pwd -P) || exit 1
t="${d%/}/$(basename "$t")"
n="${d%/}/$2"
find "$d" -maxdepth 1 -name ".projectile-saving-*" -mmin +10 -exec rm -f {} + 2>/dev/null
old=0
if [ -f "$t" ]; then old=$(wc -c < "$t"); fi
room() {
  free=$(df -Pk "$d" 2>/dev/null | tail -n 1 | sed "s/.* \([0-9][0-9]*\) *[0-9][0-9]*% .*/\1/")
  case $free in ""|*[!0-9]*) return 0;; esac
  [ $((free * 1024 + old)) -ge "$3" ]
}
place() { echo; if room "$@"; then echo place; else echo full; fi; exit; }
numbers() { printf "%s" "$1" | od -An -v -to1 | tr -d " \t\n"; echo; }
[ -w "$d" ] || place "$@"
if [ -e "$t" ]; then
  if [ ! -f "$t" ]; then echo; echo no; exit; fi
  if [ ! -w "$t" ]; then echo; echo locked; exit; fi
  [ "$4" != place ] || place "$@"
  about() { stat -c "%h %u:%g" "$1" 2>/dev/null || stat -f "%l %u:%g" "$1"; }
  was=$(about "$t")
  case $was in "1 "*) ;; *) place "$@";; esac
  if ! cp -a "$t" "$n" 2>/dev/null; then rm -f "$n"; echo; echo full; exit; fi
  if [ "$(about "$n")" != "$was" ]; then rm -f "$n"; place "$@"; fi
fi
if ! : > "$n"; then rm -f "$n"; echo; echo full; exit; fi
echo; echo beside; numbers "$t"; numbers "$n"
"#;

/// Moves the new file `$2` into the place `$1`. `$3` is how large it has to be, and `$4` the sum of the file that is there, or
/// nothing when there is none. Two windows can do this at the same moment, so whoever compares holds a lock until the new one is
/// in its place. One that a dead server left counts for two minutes at most. Two that find it at once could each take away the
/// lock of the other, so whoever has it writes its name in it and looks whether it is still there before the last step.
///
/// The shell itself makes the lock, and with `set -C` only when there is none. `mkdir` can't: the one of Ubuntu 26.04 (uutils)
/// also says that it went well when somebody else made the folder in the same moment.
const PLACE: &str = r#"
t=$(printf "$1") && n=$(printf "$2") || exit 1
gone() { rm -f "$n"; echo; echo "$1"; exit; }
[ "$(($(wc -c < "$n")))" = "$3" ] || gone short
sync "$n" 2>/dev/null
l="$(dirname "$t")/.projectile-saving-lock-$(printf "%s" "$t" | cksum | cut -d " " -f 1)"
tries=0
none=0
until (set -C; : > "$l") 2>/dev/null; do
  if [ -e "$l" ]; then none=0; else none=$((none + 1)); fi
  [ "$none" -lt 5 ] || gone full
  [ -n "$(find "$l" -maxdepth 0 -mmin +1 2>/dev/null)" ] && { rm -f "$l" 2>/dev/null || rmdir "$l" 2>/dev/null; }
  tries=$((tries + 1))
  [ "$tries" -lt 60 ] || gone busy
  sleep 0.05 2>/dev/null || sleep 1
done
me=$2
printf %s "$me" 2>/dev/null > "$l"
mine() { [ -f "$l" ] && { [ ! -s "$l" ] || [ "$(cat "$l")" = "$me" ]; }; }
unlock() { mine && rm -f "$l"; }
trap unlock EXIT
trap "exit 1" TERM INT HUP
if [ -n "$4" ]; then
  [ ! -L "$t" ] && [ "$(echo $(cksum < "$t"))" = "$4" ] || gone changed
  mine || gone busy
  mv -f "$n" "$t" 2>/dev/null || gone no
else
  if [ -e "$t" ] || [ -L "$t" ]; then gone changed; fi
  mine || gone busy
  ln "$n" "$t" 2>/dev/null && rm -f "$n" || mv -n "$n" "$t"
  [ ! -e "$n" ] || gone changed
fi
echo; echo done
"#;

/// Writes `bytes` to the file at `path`. `before` is what stands there, and `None` when there is no such file.
pub(crate) async fn save(
    server: &Server,
    directory: &str,
    path: &str,
    before: Option<&[u8]>,
    bytes: &[u8],
) -> Result<Saved, Refusal> {
    let size = bytes.len().to_string();
    let run = async |script: &str, args: &[&str]| shell(server, directory, &command(script, args)).await;
    let in_place = async {
        let place = format!("{}/{path}", directory.trim_end_matches('/'));
        let wrote = write(server, directory, &place, bytes).await?;
        Ok(wrote.map_or_else(Saved::Unclear, |()| Saved::Done))
    };
    // OpenCode's client has names that nobody has twice.
    let name = format!("{BESIDE}{}", client::message_id().replace('_', "-"));
    // A shell takes away the breaks at the end of a name.
    let said = if path.contains('\n') {
        None
    } else {
        run(PREPARE, &[&numbers(&format!("./{path}")), &name, &size, ""]).await.map_err(|error| refusal(&error))?
    };
    let said: Vec<&str> = said.iter().flat_map(|said| said.lines()).collect();
    let (place, new) = match said[..] {
        [.., "beside", place, new] => {
            let names = from_numbers(place).zip(from_numbers(new)).filter(|(_, new)| new.ends_with(&name));
            names
                .ok_or_else(|| Refusal::Failed(format!("{path} wasn't written: OpenCode's shell said an odd name.")))?
        }
        [.., "full"] => return Ok(Saved::Not(FULL.into())),
        [.., "locked"] => return Ok(Saved::Not("it can only be read".into())),
        [.., "no"] => return Ok(Saved::Not(COULD_NOT.into())),
        // It can't be made beside it, or the shell didn't understand.
        _ => return in_place.await,
    };
    let clean = async || {
        // What stays is taken away by a later save.
        run("rm -f \"$(printf \"$1\")\"", &[&numbers(&new)]).await.ok();
    };
    match write(server, directory, &new, bytes).await {
        Ok(Ok(())) => {}
        Ok(Err(why)) => {
            clean().await;
            // It doesn't say why. The empty file could be made a moment ago, so it is no matter of rights.
            return Ok(Saved::Not(if why == COULD_NOT { FULL.into() } else { why }));
        }
        Err(why) => {
            clean().await;
            return Err(why);
        }
    }
    let sum = before.map(sum).unwrap_or_default();
    let placed = run(PLACE, &[&numbers(&place), &numbers(&new), &size, &sum]).await;
    let unclear = || Saved::Unclear("OpenCode didn't say whether it is in its place".into());
    Ok(match placed.ok().flatten().as_deref().and_then(|said| said.lines().last()) {
        Some("done") => Saved::Done,
        Some("changed") => Saved::Changed,
        Some("full") => Saved::Not(FULL.into()),
        Some("busy") => Saved::Not("another window is saving it".into()),
        Some("short") => Saved::Not("only a part of it arrived".into()),
        // Nothing can take the place of a file that is mounted there by itself, as in some containers.
        Some("no") if before.is_some() => {
            let args = [&*numbers(&format!("./{path}")), &name, &size, "place"];
            let said = run(PREPARE, &args).await.map_err(|error| refusal(&error))?;
            return match said.as_deref().and_then(|said| said.lines().last()) {
                Some("place") => in_place.await,
                Some("full") => Ok(Saved::Not(FULL.into())),
                _ => Ok(Saved::Not("it couldn't be put in its place".into())),
            };
        }
        Some("no") => Saved::Not("it couldn't be put in its place".into()),
        _ => unclear(),
    })
}

/// Runs `script` with `args`, whatever shell the server has.
fn command(script: &str, args: &[&str]) -> String {
    assert!(!script.contains('\''), "it stands in such marks");
    let args = args.iter().map(|arg| {
        assert!(arg.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"\\.- ".contains(&byte)), "{arg}");
        format!(" '{arg}'")
    });
    format!("sh -c '{script}' sh{}", args.collect::<String>())
}

/// `text` as `printf` takes it. A name can be an agent's words, so nothing of it stands in a command.
fn numbers(text: &str) -> String {
    text.bytes().map(|byte| format!("\\{byte:03o}")).collect()
}

/// The other way round, as a script says it. `None`: it isn't that.
fn from_numbers(said: &str) -> Option<String> {
    let bytes = said.as_bytes().chunks(3).map(|byte| u8::from_str_radix(std::str::from_utf8(byte).ok()?, 8).ok());
    String::from_utf8(bytes.collect::<Option<Vec<_>>>()?).ok().filter(|name| name.starts_with('/'))
}

/// What `cksum` says about `bytes`: it is on every computer, unlike what makes better ones, and only has to notice a change
/// by somebody who doesn't hide it.
fn sum(bytes: &[u8]) -> String {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut sum = (at as u32) << 24;
            let mut bit = 0;
            while bit < 8 {
                sum = if sum >> 31 == 1 { sum << 1 ^ 0x04c1_1db7 } else { sum << 1 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    let add = |sum: u32, byte: u8| sum << 8 ^ TABLE[usize::from((sum >> 24) as u8 ^ byte)];
    let mut all = bytes.iter().fold(0, |sum, byte| add(sum, *byte));
    let mut size = bytes.len();
    while size > 0 {
        all = add(all, size as u8);
        size >>= 8;
    }
    format!("{} {}", !all, bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_is_the_one_of_cksum() {
        for (bytes, wanted) in [(&b""[..], "4294967295 0"), (b"123456789", "930766865 9")] {
            assert_eq!(sum(bytes), wanted);
        }
        assert_ne!(sum(&[0; 300]), sum(&[0; 301]));
    }

    #[test]
    fn nothing_of_a_name_stands_in_the_command() {
        let command = command(PLACE, &[&numbers("it's $(x) `y`"), &numbers("ż"), "3", ""]);
        assert!(command.ends_with(r"' sh '\151\164\047\163\040\044\050\170\051\040\140\171\140' '\305\274' '3' ''"));
    }

    /// A folder of its own for one test.
    #[cfg(unix)]
    struct Folder(std::path::PathBuf);

    #[cfg(unix)]
    impl Folder {
        fn new() -> Folder {
            let folder = std::env::temp_dir().join(client::message_id());
            std::fs::create_dir(&folder).unwrap();
            Folder(folder.canonicalize().unwrap())
        }

        fn at(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }

        fn run(&self, script: &str, args: &[&str]) -> Vec<String> {
            let ran =
                std::process::Command::new("sh").arg("-c").arg(command(script, args)).current_dir(&self.0).output();
            let said = String::from_utf8(ran.unwrap().stdout).unwrap();
            said.lines().skip(1).map(str::to_owned).collect()
        }

        /// Puts a new file with `new` in the place of `name`, where `known` stood. Returns what is said and what is there.
        fn place(&self, name: &str, known: Option<&str>, new: &str, size: usize) -> (String, Option<String>) {
            let beside = self.at("beside");
            std::fs::write(&beside, new).unwrap();
            let sum = known.map(|known| sum(known.as_bytes())).unwrap_or_default();
            let args = [&*numbers(&self.at(name)), &numbers(&beside), &size.to_string(), &sum];
            let said = self.run(PLACE, &args).join(" ");
            assert!(!std::path::Path::new(&beside).exists(), "nothing stays beside it");
            (said, std::fs::read_to_string(self.at(name)).ok())
        }
    }

    #[cfg(unix)]
    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_takes_its_place_only_whole_and_only_where_the_known_one_stands() {
        let folder = Folder::new();
        let said = |said: &str, there: Option<&str>| (said.to_owned(), there.map(str::to_owned));
        assert_eq!(folder.place("ż.md", None, "one", 3), said("done", Some("one")));
        assert_eq!(
            folder.place("ż.md", None, "two", 3),
            said("changed", Some("one")),
            "it never replaces an unknown one"
        );
        assert_eq!(folder.place("ż.md", Some("one"), "tw", 3), said("short", Some("one")));
        assert_eq!(folder.place("ż.md", Some("One"), "two", 3), said("changed", Some("one")));
        assert_eq!(folder.place("ż.md", Some("one"), "two", 3), said("done", Some("two")));
        // Somebody put a link there meanwhile, to a file that holds the same.
        std::os::unix::fs::symlink("ż.md", folder.at("link.md")).unwrap();
        assert_eq!(folder.place("link.md", Some("two"), "new", 3), said("changed", Some("two")));
        assert_eq!(folder.place("gone.md", Some("two"), "new", 3), said("changed", None), "it was deleted");
        std::os::unix::fs::symlink("nowhere", folder.at("odd.md")).unwrap();
        assert_eq!(folder.place("odd.md", None, "new", 3), said("changed", None));
    }

    #[cfg(unix)]
    #[test]
    fn of_two_that_save_at_once_only_one_does() {
        let folder = Folder::new();
        for round in 0..60 {
            std::fs::write(folder.at("a.md"), "one").unwrap();
            let start = std::sync::Barrier::new(2);
            let save = |mine: &str| {
                let beside = folder.at(&format!("beside-{mine}"));
                std::fs::write(&beside, mine).unwrap();
                start.wait();
                let args = [&*numbers(&folder.at("a.md")), &numbers(&beside), "3", &sum(b"one")];
                folder.run(PLACE, &args).join(" ")
            };
            let said = std::thread::scope(|scope| {
                let (first, second) = (scope.spawn(|| save("two")), scope.spawn(|| save("six")));
                [first.join().unwrap(), second.join().unwrap()]
            });
            let there = std::fs::read_to_string(folder.at("a.md")).unwrap();
            let wanted = if there == "two" { ["done", "changed"] } else { ["changed", "done"] };
            assert_eq!(said, wanted, "round {round}: {there}");
        }
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1, "no lock is left");
        // One that a dead server left doesn't hold for good.
        let mut known = std::process::Command::new("sh");
        let known = known.arg("-c").arg("printf %s \"$1\" | cksum | cut -d ' ' -f 1");
        let named = known.arg("sh").arg(folder.at("a.md")).output().unwrap();
        let lock = folder.at(&format!("{BESIDE}lock-{}", String::from_utf8(named.stdout).unwrap().trim()));
        std::fs::write(&lock, "").unwrap();
        let ran = std::process::Command::new("touch").args(["-t", "202001010000", &lock]).status();
        assert!(ran.unwrap().success());
        let there = std::fs::read_to_string(folder.at("a.md")).unwrap();
        assert_eq!(folder.place("a.md", Some(&there), "new", 3), ("done".to_owned(), Some("new".to_owned())));
        assert!(!std::path::Path::new(&lock).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_that_can_t_be_made_or_is_stopped_is_no_other_window() {
        let folder = Folder::new();
        std::fs::write(folder.at("a.md"), "one").unwrap();
        // It can never be made, and there is none, as on a full disk.
        let begins = |script: &str| script.replace("until (set -C; : > \"$l\")", "until false");
        assert_ne!(begins(PLACE), PLACE);
        std::fs::write(folder.at("beside"), "two").unwrap();
        let args = [&*numbers(&folder.at("a.md")), &numbers(&folder.at("beside")), "3", &sum(b"one")];
        assert_eq!(folder.run(&begins(PLACE), &args), ["full"]);
        assert_eq!(std::fs::read_to_string(folder.at("a.md")).unwrap(), "one");
        // Stopped by a signal while it has the lock.
        std::fs::write(folder.at("beside"), "two").unwrap();
        let stops = PLACE.replace("trap \"exit 1\" TERM INT HUP\n", "trap \"exit 1\" TERM INT HUP\nkill -TERM $$\n");
        assert_ne!(stops, PLACE);
        folder.run(&stops, &args);
        let locks = || {
            let all = std::fs::read_dir(&folder.0).unwrap().map(|one| one.unwrap().path());
            all.filter(|one| one.to_string_lossy().contains("saving-lock")).collect::<Vec<_>>()
        };
        assert_eq!(locks(), <[std::path::PathBuf; 0]>::default(), "the lock is gone");
        // Somebody else has taken it away and has one now.
        std::fs::write(folder.at("beside"), "two").unwrap();
        let has = "trap \"exit 1\" TERM INT HUP\n";
        let taken = PLACE.replace(has, &format!("{has}printf other > \"$l\"\n"));
        assert_ne!(taken, PLACE);
        assert_eq!(folder.run(&taken, &args), ["busy"]);
        assert_eq!(std::fs::read_to_string(folder.at("a.md")).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&locks()[0]).unwrap(), "other", "theirs stays");
        // An older version made folders, and one that was left goes too.
        let lock = locks().remove(0);
        std::fs::remove_file(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        let ran = std::process::Command::new("touch").args(["-t", "202001010000"]).arg(&lock).status();
        assert!(ran.unwrap().success());
        let said = folder.place("a.md", Some("one"), "two", 3);
        assert_eq!(said, ("done".to_owned(), Some("two".to_owned())));
        assert_eq!(locks(), <[std::path::PathBuf; 0]>::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_is_made_beside_the_real_one() {
        let folder = Folder::new();
        std::fs::create_dir(folder.at("docs")).unwrap();
        std::fs::write(folder.at("docs/it's a.md"), "one").unwrap();
        std::os::unix::fs::symlink("docs/it's a.md", folder.at("link.md")).unwrap();
        let prepare = |path: &str, size: &str| {
            let said = folder.run(PREPARE, &[&numbers(path), ".projectile-saving-1", size, ""]);
            let names = said[1..].iter().map(|name| from_numbers(name).expect("a name"));
            [said[0].clone()].into_iter().chain(names).collect::<Vec<_>>()
        };
        let beside = folder.at("docs/.projectile-saving-1");
        assert_eq!(prepare("./link.md", "9"), ["beside", &folder.at("docs/it's a.md"), &beside]);
        assert_eq!(std::fs::read_to_string(&beside).unwrap(), "", "nobody else reads the old one there");
        // One that was left there long ago goes with the next save, and one of another window stays.
        let old = folder.at("docs/.projectile-saving-0");
        std::fs::write(&old, "half").unwrap();
        let ran = std::process::Command::new("touch").args(["-t", "202001010000", &old]).status();
        assert!(ran.unwrap().success());
        assert_eq!(prepare("./docs/new.md", "9")[0], "beside");
        assert!(!std::path::Path::new(&old).exists() && std::path::Path::new(&beside).exists());
        assert_eq!(prepare("./new/deep/one.md", "9")[1], folder.at("new/deep/one.md"));
        assert_eq!(prepare("./docs", "9"), ["no"]);
        // One with two names is written in place, so that both have it, but only when it fits.
        std::fs::hard_link(folder.at("docs/it's a.md"), folder.at("twin.md")).unwrap();
        assert_eq!(prepare("./twin.md", "9"), ["place"]);
        assert_eq!(prepare("./twin.md", "9000000000000000"), ["full"]);
        // The person's own names, as they are.
        for name in [r"back\temp.txt", r"trail\\two.txt", "dir\\t\\0101/x\r", " a  b ", "%s$(x)", "-n", "*"] {
            let path = folder.at(name);
            std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(&path, "one").unwrap();
            assert_eq!(prepare(&format!("./{name}"), "9")[1], path);
            assert_eq!(folder.place(name, Some("one"), "two", 3), ("done".to_owned(), Some("two".to_owned())));
        }
    }
}
