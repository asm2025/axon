# I2 verification (human checks)

## Create the first vault archive

- **Item:** choose the vault password and store it in the password manager; run `./vault.sh init`, `./vault.sh pack`, and confirm `./vault.sh check` prints `the vault matches`; commit `!ref/vault.7z` alone.
- **Why an agent cannot:** the password is a person's secret, shared out of band.
- **Trigger:** I2 exit.
