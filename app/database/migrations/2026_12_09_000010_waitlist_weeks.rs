//! How many joined the waitlist each week, and how many of those confirmed, for the staff page. Unconfirmed rows are
//! deleted after a week and anyone can leave, so the waitlist itself can't say how many joined in a past week: these
//! are counts alone, with nothing about anyone, kept up by a trigger whichever way a row is added or confirmed. A
//! confirmation counts in the week its row was added, so each week reads as joined against confirmed.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
CREATE TABLE waitlist_weeks (
    week DATE PRIMARY KEY,
    submitted INTEGER NOT NULL DEFAULT 0,
    confirmed INTEGER NOT NULL DEFAULT 0
);

CREATE FUNCTION waitlist_weeks_count() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    joined BOOLEAN := TG_OP = 'INSERT';
    confirmed BOOLEAN := NEW.confirmed_at IS NOT NULL AND (TG_OP = 'INSERT' OR OLD.confirmed_at IS NULL);
BEGIN
    IF joined OR confirmed THEN
        INSERT INTO waitlist_weeks AS w (week, submitted, confirmed)
        VALUES (date_trunc('week', NEW.created_at)::date, joined::int, confirmed::int)
        ON CONFLICT (week) DO UPDATE SET submitted = w.submitted + EXCLUDED.submitted,
                                         confirmed = w.confirmed + EXCLUDED.confirmed;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER waitlist_weeks_count AFTER INSERT OR UPDATE OF confirmed_at ON waitlist
    FOR EACH ROW EXECUTE FUNCTION waitlist_weeks_count();

-- The rows there are now: what's been pruned or left before this is gone
INSERT INTO waitlist_weeks (week, submitted, confirmed)
SELECT date_trunc('week', created_at)::date, count(*), count(confirmed_at) FROM waitlist GROUP BY 1;
"#;
