# Deleting customers' data

Status: approved by Nathan on 8 Dec 2026 (sc-9532, decisions 8 and 9).
Rows marked *not built* name their story.

## What a customer can delete

| Action | Who, with what | What happens | Built? |
|---|---|---|---|
| Leave the waitlist | Anyone, with the link in the confirmation email | The row and its emails go at once | Yes (`waitlist.rs`) |
| Cancel renewal | Billing owner or admin, signed in | The plan runs to the end of the period | Yes (sc-9503) |
| Delete a plane | An owner: confirmed on a device, or from the web app alone | Stopped at once; state deleted after 14 days (device-confirmed) or 30 days (web app alone, so a stolen web sign-in can't destroy a plane quickly) unless an owner's device undoes it; replica and backups gone by day 30 | *No:* sc-9504, sc-10772 |
| Delete an organization | An admin: signed in, plus a device signature if it has a plane | Renewal cancelled; planes deleted as above; records purged after 30 days | *No:* sc-10770 |
| Delete their own account | Anyone, signed in | Leaves their organizations; records purged after 30 days | *No:* sc-10770 |
| Erasure request | Anyone, by email | Handled as in DocSpring's Privacy Request and Breach Runbook, sections 1 to 5 | Process only |

## What we keep afterwards

- Billing records in Stripe, for as long as accounting law requires.
- A minimal record of the organization: its name, plan and dates.
- Security logs, for their period.
- Audit entries under Object Lock, until their retention ends (90 days for every beta plane). They're sealed to the customer's auditor key, which we
  never hold.
- The deletion record itself, so it can be applied again after a restore.

## Deleting a plane by hand

Until it's automatic (sc-10772), do it only on a device-signed request. Today that means none, since the API refuses
plane deletes.

1. Suspend the cell: `fleetlayer-cells suspend <cell>`. Record the request and the date in the plane's Shortcut story.
2. After 14 days (device-confirmed) or 30 days (web app alone): `fleetlayer-cells delete <cell> --yes`. That deletes the namespace, volume and Secrets.
3. Delete the replica, which `delete` leaves in the cells bucket under the cell's prefix (`<cell>/` by default). The
   escrowed key stays in the provisioner's append-only log; with the replica gone, it opens nothing.
4. Delete the plane's backups that aren't under Object Lock.
5. Write the deletion to the erasure ledger, with when any remaining copy expires.
6. Never tell the customer that every copy is gone while one remains.
