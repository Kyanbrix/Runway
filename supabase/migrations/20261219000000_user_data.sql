-- One row per account: the whole Runway data file as JSON, plus a revision
-- number. A device writes over the revision it read (`rev = n`), so two
-- devices can't overwrite each other; the loser reads again and merges.
create table public.user_data (
    user_id uuid primary key default auth.uid() references auth.users on delete cascade,
    rev bigint not null default 0,
    data jsonb,
    updated_at timestamptz not null default now()
);

alter table public.user_data enable row level security;

create policy "read own data" on public.user_data
    for select to authenticated using (user_id = (select auth.uid()));
create policy "create own data" on public.user_data
    for insert to authenticated with check (user_id = (select auth.uid()));
create policy "update own data" on public.user_data
    for update to authenticated
    using (user_id = (select auth.uid()))
    with check (user_id = (select auth.uid()));

revoke all on public.user_data from anon, authenticated;
grant select, insert, update on public.user_data to authenticated;

create function public.user_data_touch() returns trigger
    language plpgsql set search_path = '' as $$
begin
    new.updated_at := now();
    return new;
end;
$$;

create trigger user_data_touch before update on public.user_data
    for each row execute function public.user_data_touch();
