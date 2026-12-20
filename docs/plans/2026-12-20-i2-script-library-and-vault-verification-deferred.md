# I2 deferred verification (human checks waiting on an outside condition)

## Run the script tests on macOS

- **Item:** run `bash tests/scripts/run.sh` with stock `/bin/bash` 3.2 and Homebrew's `sevenzip` (`7zz`) only, with `7z` not installed; all tests pass.
- **Why an agent cannot:** there is no macOS machine here, and downloading the `7zz` binary into a container was refused.
- **Trigger:** a macOS machine is available, at the latest the I8 README walk-through.

## Run the script tests with PowerShell on Linux or macOS

- **Item:** run `bash tests/scripts/run.sh` with PowerShell 7 on Linux or macOS and 7-Zip installed; all tests pass, including the Unix file-mode checks for the PowerShell half (`init_permissions` and `unpack_permissions`).
- **Why an agent cannot:** this machine is Windows, where `$IsWindows` skips the Unix mode code, and the Linux test container has no PowerShell.
- **Trigger:** a Linux or macOS machine with PowerShell 7 is available, at the latest the I7 Linux and Windows CI work.
