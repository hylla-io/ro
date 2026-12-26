PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
INSERT INTO meta VALUES('household_key','7UxoC5WsVZYPZKMCQ7KnONIVmlCVUNcFXz1X2M9ZKao');
INSERT INTO meta VALUES('household_root','{"first":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho","owner":"ediGM3Ex2vAfYIx3s51XJ_SWb348RAnpOZYrY70Fbug"}');
INSERT INTO meta VALUES('household_code_waits','ediGM3Ex2vAfYIx3s51XJ_SWb348RAnpOZYrY70Fbug');
INSERT INTO meta VALUES('device_model:IAFTJt5bzPYdP3vrHh8LIg','Mac');
INSERT INTO meta VALUES('mac_id','ti8siUkRkt0vI781n5nvHg');
INSERT INTO meta VALUES('device_model:yFQc3jKqbdmLVRxXSg4CeQ','Mac');
INSERT INTO meta VALUES('device_model:8qXv5mjOVjr3qb_0Wf152g','iPhone');
INSERT INTO meta VALUES('device_model:2N-096SHc6cBN4L8jJc1mA','iPad');
INSERT INTO meta VALUES('household_heard','{"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U":1800000001,"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":1800000001,"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg":1800000001,"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc":1800000001,"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":1800000001}');
INSERT INTO meta VALUES('household_joined','1');
INSERT INTO meta VALUES('household_places','{"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U":{"name":"my-mini","listen":["100.64.0.3"],"since":1800000001},"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":{"name":"my-laptop","listen":["100.64.0.2"],"since":1800000001}}');
CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        last_seen INTEGER,
        history_cursor INTEGER NOT NULL DEFAULT 0
    ) STRICT;
INSERT INTO devices VALUES('IAFTJt5bzPYdP3vrHh8LIg','my-laptop',x'5494aa43f3089d114ab69c0443703f47630cab7b2c5abbd24b4aa797d1003b53',1,NULL,0);
INSERT INTO devices VALUES('yFQc3jKqbdmLVRxXSg4CeQ','my-mini',x'a0198276f157859dde7984e6f6218d36b07b8916ff66e02db25e37a061868241',1,NULL,0);
INSERT INTO devices VALUES('8qXv5mjOVjr3qb_0Wf152g','Pocket',x'db37892f01317443db6192a14c8059fe03faf672214c9279ac455b8e70c59a81',1,NULL,0);
INSERT INTO devices VALUES('2N-096SHc6cBN4L8jJc1mA','Tablet',x'e9be722a501d6ded977bd4876c625354b81a72fa935fa03522e069f0ea5f7ec8',1,NULL,0);
CREATE TABLE tombstones (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        origin TEXT NOT NULL,
        kind TEXT NOT NULL,
        url TEXT NOT NULL DEFAULT '',
        start_at INTEGER NOT NULL DEFAULT 0,
        end_at INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL DEFAULT 0,
        UNIQUE (kind, url, start_at, end_at, at)
    ) STRICT;
CREATE TABLE peers (
        mac_id TEXT PRIMARY KEY,
        mac_profile TEXT,
        mac_cursor INTEGER NOT NULL DEFAULT 0,
        tombstone_cursor INTEGER NOT NULL DEFAULT 0,
        local_profile TEXT,
        local_cursor INTEGER NOT NULL DEFAULT 0,
        sent_tombstone_cursor INTEGER NOT NULL DEFAULT 0,
        last_sync INTEGER
    ) STRICT;
CREATE TABLE echoes (
        id INTEGER PRIMARY KEY
    ) STRICT;
CREATE TABLE pending_links (
        device_id TEXT PRIMARY KEY,
        created_at INTEGER NOT NULL,
        share TEXT,
        value TEXT,
        asked_at INTEGER,
        contested INTEGER NOT NULL DEFAULT 0,
        model TEXT
    ) STRICT;
CREATE TABLE presence (
        device_id TEXT PRIMARY KEY,
        kind TEXT,
        updated_at INTEGER NOT NULL,
        tabs TEXT NOT NULL
    ) STRICT;
CREATE TABLE applied_ops (
        device_id TEXT NOT NULL,
        op_id TEXT NOT NULL,
        outcome TEXT NOT NULL,
        applied_at INTEGER NOT NULL,
        PRIMARY KEY (device_id, op_id)
    ) STRICT;
CREATE TABLE sync_trash (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        removed_at INTEGER NOT NULL,
        device TEXT NOT NULL,
        body TEXT NOT NULL
    ) STRICT;
CREATE TABLE household (
        key TEXT NOT NULL,
        writer TEXT NOT NULL,
        record TEXT NOT NULL,
        PRIMARY KEY (key, writer)
    ) STRICT;
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":0,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"4cFBkNLc_JTaJMQCqNYnF_xSm7z9UM_YycKLReOPYInZ-idN3reB4L0gZTJOsRcDZd5umqu-_EghLagObXgTDw"}');
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/name','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/name","value":"my-mac","at":{"wall_ms":1800000001000,"n":1,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"IRk1K9RpKr_gPVbnQ0LjCEf3lMw8UyCLKhv3GmxDXhsRhbIxnQinGfEZMTvFfkRsYCthP3lMXatK9yuCJD-vCA"}');
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/listen','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/listen","value":["100.64.0.1"],"at":{"wall_ms":1800000001000,"n":2,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"a3PUT1jHwoE0mrmVfLTA-U7QIkgXDkBleSsdO8S6ehKLK03BvrykaGNOimGFX-sL5tai7yAPB92rB08af24HDQ"}');
INSERT INTO household VALUES('runner/library/rooms','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"runner/library/rooms","value":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho","at":{"wall_ms":1800000001000,"n":3,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"fadIb5iHPlcnrXXiPLKD1lpkedJpf1HQmGu_9wcRXvqo7XtjK4ATGW03hqUmDQ6Tguo37gnxTqsUwqRpRd3ACA"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":4,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"W4U_CxQ9YEQwtRCo_Fq0BphIPBBh4j3fjJ_38S63dvcAjYJ2aprWBHTgmP1JSJN8RVYoyaCykrNYlsOv-uTiDg"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/name','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/name","value":"my-laptop","at":{"wall_ms":1800000001000,"n":5,"by":"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4"},"sig":"6eLkUD4Bez2w22Af0Xk_DJSUB2JGVhSyUOFaorbbIyleprY5XTgNIvfgnLVkZLikZa7Y8QfhSU1OKifgArMNDg"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/listen','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/listen","value":["100.64.0.2"],"at":{"wall_ms":1800000001000,"n":6,"by":"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4"},"sig":"OuU8hho1EPTQ2AL0CeNfHVDUEimv2PXB_YurJvgOdXcY4igPgmUBn5Drge6RDXWpJIQmmJs6Cfu5ab_Vf7vEAg"}');
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":7,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"JXgRukmtKcCVqS7nHIqiISajhKpCNqYEqu4ydzjrT7UcXpb5TJmevOCIpQd7d--XZ3LoCrGJSMV982XU3nwZAw"}');
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/name','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/name","value":"my-mini","at":{"wall_ms":1800000001000,"n":8,"by":"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U"},"sig":"7YJ2DsmMrYxp5imjjI2vWlGyELJ0TqtyDN4hFICS5GbG_z68G0Ut_6znrcf2Bvl9LHzJs3WU2EOVygdDyhuoCg"}');
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/listen','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/listen","value":["100.64.0.3"],"at":{"wall_ms":1800000001000,"n":9,"by":"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U"},"sig":"PEgueQQ-wJoUMVIsLl15zPuikO_G0dl6Y6dwKfLJLasHnwD5M1IUs6EenYrtjout3pqycsHGv-h6PDfGxEuFDg"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/joined","value":{"kind":"iPhone"},"at":{"wall_ms":1800000001000,"n":10,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"GipLZ1P3uedaBzR9sdgrhUP5OTKx1bIHx-xM2CuSl_eWTVL5HkzcGfd6Ah064udetFFmegjRzKxysIwZbI35DQ"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/label','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/label","value":{"kind":"iPhone","name":"Pocket"},"at":{"wall_ms":1800000001000,"n":11,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"YRWMrgqih9gRDLV3PiLLArB7FG1X4jSI4TFpFv9kLQGxAj38M034smf-IUkz3eQTmxupKwY1a6uY6y4WuEFoAA"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/name','WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/name","value":"Pocket","at":{"wall_ms":1800000001000,"n":11,"by":"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc"},"sig":"154DSAPtW6qcERiA3LYexqJLAA73AyfSd3LtCGW5cLJNJcOvYKMzbMyHx0X-MePZomvh5Ejk2fClyHk4SB2nAw"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/joined","value":{"kind":"iPad"},"at":{"wall_ms":1800000001000,"n":12,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"JlmTdnoNOBsjxL8e09NW2cjI8bRoOYnh8EZR0qIs8Yo7zZ1u_MdvLvE00nzD-T8ZUp5RIkWU3XyiuM83XWm0Cg"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/label','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/label","value":{"kind":"iPad","name":"Tablet"},"at":{"wall_ms":1800000001000,"n":13,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"6GrXqHx0cUDDbYxf8QVsnH_nuNQVxp1eNGF46Rvza968Nj0wPiDrrHaaYyVrgTwMsdNC3QCgAGrgIyWPaAptAw"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/name','FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/name","value":"Tablet","at":{"wall_ms":1800000001000,"n":13,"by":"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg"},"sig":"ypT6y4lwmo7L8XnlS33c8Fs0gyTi2NKfdsjLrcE6nfjao5suzWPpa2eHyR-mInxdk5CP41SqeBeARjcqT2BLCA"}');
CREATE TABLE household_members (
        device_id TEXT PRIMARY KEY,
        member TEXT NOT NULL UNIQUE
    ) STRICT;
INSERT INTO household_members VALUES('IAFTJt5bzPYdP3vrHh8LIg','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4');
INSERT INTO household_members VALUES('yFQc3jKqbdmLVRxXSg4CeQ','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U');
INSERT INTO household_members VALUES('8qXv5mjOVjr3qb_0Wf152g','WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc');
INSERT INTO household_members VALUES('2N-096SHc6cBN4L8jJc1mA','FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg');
CREATE TABLE household_links (
        mac_id TEXT PRIMARY KEY,
        member TEXT,
        link TEXT NOT NULL,
        joined_at INTEGER NOT NULL,
        last_ok INTEGER,
        offset_secs INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'ok'
    ) STRICT;
CREATE TABLE introductions (
        id TEXT PRIMARY KEY,
        a TEXT NOT NULL,
        b TEXT NOT NULL,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        UNIQUE (a, b)
    ) STRICT;
INSERT INTO introductions VALUES('B4PBDJhC6G9Tkp6JLuOoCw','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc',x'3e0d78f47f0bbde54ee76ae6193015e213a5d2be8374a0a0af55cb254b4ea97c',1800000001);
INSERT INTO introductions VALUES('49WNUU43AV2jrL0BCACczQ','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc',x'2dc3122f89caf544e54e786da4dea6a74e0e20fcdd4763ba2b9da3dd8c152861',1800000001);
INSERT INTO introductions VALUES('2RGOeoD9xfE_N9iXRHXCvA','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg',x'9e6e5ecac9faf30350ee4eefb3c9f6bfb0cfd0ea595c4e9fcb7f8d33808ec9cc',1800000001);
INSERT INTO introductions VALUES('HJ2ZQMaYNgcyz6BhH65K6Q','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg',x'181d5c624ea8408177a3548d39e59e5d638621223f8ddb342d40d52f22bb3902',1800000001);
CREATE TABLE pair_secrets (
        device TEXT PRIMARY KEY,
        id TEXT NOT NULL,
        secret BLOB NOT NULL,
        introduced_by TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
COMMIT;
PRAGMA user_version=4;
