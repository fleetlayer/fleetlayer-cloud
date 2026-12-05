#!/usr/bin/env python3
"""Lint the SQL of every migration added since <base-ref> with Squawk, for statements that lock a table the app is
using: a column added NOT NULL to a table with rows, a constraint or foreign key validated in place (add it NOT VALID,
then VALIDATE in a later statement), a table rewrite, a migration with no lock_timeout. The SQL is read from the
migration's Rust string literals (migration_safety.sql_of).

Usage: squawk_migrations.py <base-ref>   (a pull request's base, or the previous main). Migrations already on the
base have run in production and aren't checked again. A deliberate exception goes in the migration's SQL, on the line
before the statement: `-- squawk-ignore <rule>`, with the reason in a comment line above it (Squawk reads the rest of
the ignore line as rule names).
"""

import os
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(__file__))
from migration_safety import MIGRATIONS, run, sql_of  # noqa: E402

# Each rule left out, and why.
EXCLUDED = [
    # Dropping is the contract step: migration_safety.py fails a drop of anything the release serving still reads.
    "ban-drop-column",
    "ban-drop-table",
    "ban-drop-constraint",
    # Laravel Rust runs each migration in a transaction, where Postgres refuses CREATE INDEX CONCURRENTLY. The tables
    # are small today; a big table's index gets its own migration outside a transaction when that's possible.
    "require-concurrent-index-creation",
    # A migration may rightly run long (a backfill); lock_timeout, which Squawk still requires, is what protects traffic.
    "require-statement-timeout",
    # Style, not safety.
    "prefer-identity",
    "prefer-bigint-over-int",
    "prefer-bigint-over-smallint",
]


def main(base):
    added = [
        line.split("\t", 1)[1]
        for line in run("git", "diff", "--name-status", "--diff-filter=A", f"{base}...HEAD", "--", MIGRATIONS).splitlines()
        if line.endswith(".rs")
    ]
    if not added:
        print("squawk: no new migrations.")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        files = []
        for path in added:
            # Named after the migration, so Squawk's report points at it.
            out = os.path.join(tmp, os.path.basename(path)[: -len(".rs")] + ".sql")
            with open(out, "w") as f:
                f.write(sql_of(open(path).read()) + ";\n")
            files.append(out)
        result = subprocess.run(
            ["squawk", "--pg-version", "17", "--assume-in-transaction", "--exclude", ",".join(sorted(EXCLUDED)), *files]
        )
    if result.returncode != 0:
        print(
            "\nThese migrations' SQL (read from the .rs files under " + MIGRATIONS + ") would lock a table the app uses.\n"
            "Start each with `SET LOCAL lock_timeout = '5s';`, add constraints NOT VALID and VALIDATE them separately,\n"
            "and add a NOT NULL column with a default. A deliberate exception: `-- squawk-ignore <rule>`, its reason on the line above.",
            file=sys.stderr,
        )
        return 1
    print(f"squawk: {len(added)} new migration(s), no findings.")
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1]))
