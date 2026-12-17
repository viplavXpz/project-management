-- The project draft (AI helper plan, Phase 1, 17 Dec 2026): a new project is previewed and created
-- whole, from one document. The document may carry a few words about the brief ("30 second
-- product film, studio-lit, three pack shots"), which the studio sees on the project. Brief files
-- still go through the brief uploads once the project exists.
--
-- Studio-only: the client's project view never reads it.

alter table app.projects add column brief_note text null
    check (brief_note is null or (btrim(brief_note) <> '' and char_length(brief_note) <= 2000));
grant update (brief_note) on app.projects to xp_app;
