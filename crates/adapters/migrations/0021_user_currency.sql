alter table users add column currency text
    check (currency ~ '^[A-Z]{3}$');
