# I2 deferred verification (human checks waiting on an outside condition)

## Run the script tests on macOS

- **Item:** run `bash tests/scripts/run.sh` with stock `/bin/bash` 3.2 and Homebrew's `sevenzip` (`7zz`) only, with `7z` not installed; all tests pass.
- **Why an agent cannot:** there is no macOS machine here, and downloading the `7zz` binary into a container was refused.
- **Trigger:** a macOS machine is available, at the latest the I8 README walk-through.
