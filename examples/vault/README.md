# Example vault

A small vault with one subject (`rust`, eight lessons in two modules), five days
of logged evidence, a resume note, vetted links, and one runnable lab. No agent
CLI or `hc` is needed to inspect it.

## Try it

From the repository root, after installing `opsi`:

    OPSI_NOW=2026-11-12T09:00:00Z opsi --vault examples/vault map
    OPSI_NOW=2026-11-12T09:00:00Z opsi --vault examples/vault today

`OPSI_NOW` pins the clock to the day after the last logged session, so `today`
shows one review due, one exam ready, the next lesson and one review coming up.
Without `OPSI_NOW`, the same commands run against today's clock.

Other read-only commands to inspect the vault:

    opsi --vault examples/vault log
    opsi --vault examples/vault lab rust r1.4
    opsi --vault examples/vault resources rust
    opsi --vault examples/vault graph lint

To run the lab's checker without logging evidence (it still saves the last
output under `.opsimath/checks/`):

    opsi --vault examples/vault check rust r1.4 --no-record

To try the desktop app without an agent subscription, `app/tools/demo-vault.sh`
builds a temporary vault with a stand-in `hc` and sample conversations.
