-- What each channel is for, shown to the model in the transcript header
-- instead of the Discord topic. Edited with /config. Ids are Discord
-- snowflakes as TEXT, like the user ids of roast_stats; updated_at is RFC 3339
-- TEXT (the sqlx Any driver has no date types).
CREATE TABLE channel_descriptions (
    channel_id  TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    updated_by  TEXT NOT NULL
);

-- Default descriptions of the "MEMES de TN (v2)" channels (guild
-- 1405856651684347914). Seeded here rather than at startup: a migration runs
-- once, so a description changed or cleared with /config is never brought back
-- by a restart. ⚡-rules and moderator-only have no description.
INSERT INTO channel_descriptions (channel_id, description, updated_at, updated_by) VALUES
    -- 📜-général
    ('1405856652166565939', 'Salon général : on y parle de tout et n''importe quoi.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🎮-jeux
    ('1405856652166565940', 'On y parle vraiment de jeux vidéo.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🗿-memes
    ('1405856652166565941', 'Un peu tout et n''importe quoi, du moment que c''est drôle.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- ✨-news-ai
    ('1405872403673780264', 'Comme #memes mais lié à l''IA : de l''info ou des memes sur l''IA, un peu de tout du moment que ça parle d''IA.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🏎️-memes-de-f1
    ('1405889907829899276', 'Comme #memes, mais sur la F1 : des trucs drôles ou des infos sur la F1.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🎰-random-gacha
    ('1405940696225022094', 'News et trucs drôles sur les gachas.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 😎-flex-des-invocs
    ('1405940779406594189', 'On y flex nos invocations de gacha.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 💻-programming
    ('1407718011078705202', 'Tweets et posts sur des technologies et des façons de programmer.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🔐-privacy
    ('1409133336512692236', 'Sécurité et vie privée sur Internet, et comment la protéger.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- ⚖️-politique
    ('1410377096760397946', 'On y parle de politique.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🎎-anime
    ('1413217081733939392', 'On y parle d''animé.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🛠️-hardware
    ('1444504547727773766', 'Surtout du matériel informatique : machines, composants.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 💸-jeux-gratuits
    ('1451613049445154917', 'Un bot y poste les jeux gratuits Steam et Epic ; on n''y appelle pas Some(roast).', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🎵-music
    ('1474891864900505681', 'On y parle de musique.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🗞️-actu
    ('1476507710798299187', 'La partie sérieuse : des infos, sans chercher à être drôle.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- ⚽-sport
    ('1523669169349066872', 'On y parle de sport (par exemple la Coupe du monde).', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 🎬-audiovisuel
    ('1530932910629326909', 'Films, cinéma, YouTube, séries, mais pas l''animé.', '2026-12-04T00:00:00+00:00', 'seed'),
    -- 👨‍💼-emploi
    ('1543294927176335432', 'Quelques annonces d''emploi.', '2026-12-04T00:00:00+00:00', 'seed')
ON CONFLICT (channel_id) DO NOTHING;
