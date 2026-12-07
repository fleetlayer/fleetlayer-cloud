// Drops and creates the database DATABASE_URL names, so each run of scripts/ci/e2e starts from nothing. With the pg
// package e2e/ already has, so a build box needs no Postgres client of its own.
import pg from 'pg'

const url = new URL(process.env.DATABASE_URL ?? '')
const db = decodeURIComponent(url.pathname.slice(1))
if (!/^\w+$/.test(db)) throw new Error(`DATABASE_URL names the database "${db}": letters, digits and underscores only`)
url.pathname = '/postgres'
const client = new pg.Client({ connectionString: url.toString() })
await client.connect()
await client.query(`DROP DATABASE IF EXISTS ${db} WITH (FORCE)`)
await client.query(`CREATE DATABASE ${db}`)
await client.end()
