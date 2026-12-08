# Support access to a customer's plane

Status: approved by Nathan on 8 Dec 2026 (sc-9532, decisions 5 and 6). The windows themselves are *not built* (sc-10773). Until they are, the
interim rule below holds.

## What staff and agents may see

- **Without asking:**
  - account, organization and billing records in the staff console (`/staff`);
  - the waitlist;
  - each plane's state as this app knows it (asked for, starting, running, failed, suspended);
  - the cells job's health.
- **Only in a support access window:** a plane's own data (its nodes, people, sessions, routing, policy). This is
  everything in the cell's database, including the customer's webhook signing secrets.
- **Never, window or not:** sealed messages, events, audit entries, backups or synced files. We don't hold the keys.
  We never approve anything or speak as a person.

Agents doing support count as staff and follow the same rules. Every session that touches customer records or support
mail runs on an AI account under commercial terms with a DPA (the Anthropic API or an equivalent), never on a
subscription account.

## Until windows are built

- Nobody reads a customer cell's database, volume or replica, or runs `kubectl exec` in a cell's namespace, without
  two things:
  - the customer's written consent in the support thread;
  - a Shortcut story with the `Support access` label (or `Incident`), naming the cell, the reason and who looked.
- Restoring a replica with the escrowed key is a support access too. It needs the same consent unless it's part of an
  incident; then the incident's story records it.

## The windows (to build, sc-10773)

1. Staff ask for a window in the staff console, with a reason and a ticket.
2. An owner's device approves it in the Fleetlayer app. It lasts up to an hour, and the customer can close it.
3. The cell accepts a short-lived credential only while the window is open. Every action becomes an audit entry signed
   by the cell, and the customer sees open and past windows on the dashboard.
4. **Emergency window:** only for security, abuse or a legal order, and without approval. The customer is told within
   24 hours unless the law forbids it. Each one is recorded as an incident ([incidents.md](incidents.md)).
