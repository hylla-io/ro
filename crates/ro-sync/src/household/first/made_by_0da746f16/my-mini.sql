PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
INSERT INTO meta VALUES('household_key','IEcHJzkHkdr7J_1-e__anR3DUTdIOYZq6btUrwkX5Zg');
INSERT INTO meta VALUES('household_root','{"first":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho","owner":"ediGM3Ex2vAfYIx3s51XJ_SWb348RAnpOZYrY70Fbug"}');
INSERT INTO meta VALUES('household_peer:ti8siUkRkt0vI781n5nvHg','{"seen":{"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U":{"wall_ms":1800000001000,"n":9,"by":"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U"},"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":{"wall_ms":1800000001000,"n":6,"by":"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4"},"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg":{"wall_ms":1800000001000,"n":13,"by":"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg"},"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc":{"wall_ms":1800000001000,"n":11,"by":"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc"},"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":{"wall_ms":1800000001000,"n":13,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"}},"digests":{"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U":{"n":2,"sum":"29caa487cdcb6e267e177bcfbaeb2926"},"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":{"n":2,"sum":"24c820d658368c3281b36313db5c9e29"},"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg":{"n":1,"sum":"ca94facb89709a8ecbf179e54b7ddcf0"},"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc":{"n":1,"sum":"d79e034803ed5baa9c111880dcb61ec6"},"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":{"n":5,"sum":"53b4b6414ccf24b110ffc8362bd25f75"}},"holds":{"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":["6GrXqHx0cUDDbYxf","YRWMrgqih9gRDLV3","IRk1K9RpKr_gPVbn","a3PUT1jHwoE0mrmV","fadIb5iHPlcnrXXi"]},"ledger":{"n":5,"sum":"8549f6b384b97a652bc17c900f6708edd3c63aa2a53ad0395787015680975b35"},"names":{"n":0,"sum":"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}}');
INSERT INTO meta VALUES('household_heard','{"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U":1800000001,"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":1800000001,"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg":1800000002,"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc":1800000002,"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":1800000001}');
INSERT INTO meta VALUES('household_places','{"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4":{"name":"my-laptop","listen":["100.64.0.2"],"since":1800000001},"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho":{"name":"my-mac","listen":["100.64.0.1"],"since":1800000001}}');
INSERT INTO meta VALUES('household_joined','1');
CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        last_seen INTEGER,
        history_cursor INTEGER NOT NULL DEFAULT 0
    ) STRICT;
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
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":7,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"JXgRukmtKcCVqS7nHIqiISajhKpCNqYEqu4ydzjrT7UcXpb5TJmevOCIpQd7d--XZ3LoCrGJSMV982XU3nwZAw"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":4,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"W4U_CxQ9YEQwtRCo_Fq0BphIPBBh4j3fjJ_38S63dvcAjYJ2aprWBHTgmP1JSJN8RVYoyaCykrNYlsOv-uTiDg"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/name','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/name","value":"my-laptop","at":{"wall_ms":1800000001000,"n":5,"by":"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4"},"sig":"6eLkUD4Bez2w22Af0Xk_DJSUB2JGVhSyUOFaorbbIyleprY5XTgNIvfgnLVkZLikZa7Y8QfhSU1OKifgArMNDg"}');
INSERT INTO household VALUES('device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/listen','EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4','{"key":"device/EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4/listen","value":["100.64.0.2"],"at":{"wall_ms":1800000001000,"n":6,"by":"EM0mu8mXycHsHaF-ncjWyWb_QETLIGtK732sOT0UIy4"},"sig":"OuU8hho1EPTQ2AL0CeNfHVDUEimv2PXB_YurJvgOdXcY4igPgmUBn5Drge6RDXWpJIQmmJs6Cfu5ab_Vf7vEAg"}');
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/joined","value":{"kind":"mac"},"at":{"wall_ms":1800000001000,"n":0,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"4cFBkNLc_JTaJMQCqNYnF_xSm7z9UM_YycKLReOPYInZ-idN3reB4L0gZTJOsRcDZd5umqu-_EghLagObXgTDw"}');
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/name','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/name","value":"my-mac","at":{"wall_ms":1800000001000,"n":1,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"IRk1K9RpKr_gPVbnQ0LjCEf3lMw8UyCLKhv3GmxDXhsRhbIxnQinGfEZMTvFfkRsYCthP3lMXatK9yuCJD-vCA"}');
INSERT INTO household VALUES('device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/listen','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho/listen","value":["100.64.0.1"],"at":{"wall_ms":1800000001000,"n":2,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"a3PUT1jHwoE0mrmVfLTA-U7QIkgXDkBleSsdO8S6ehKLK03BvrykaGNOimGFX-sL5tai7yAPB92rB08af24HDQ"}');
INSERT INTO household VALUES('runner/library/rooms','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"runner/library/rooms","value":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho","at":{"wall_ms":1800000001000,"n":3,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"fadIb5iHPlcnrXXiPLKD1lpkedJpf1HQmGu_9wcRXvqo7XtjK4ATGW03hqUmDQ6Tguo37gnxTqsUwqRpRd3ACA"}');
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/name','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/name","value":"my-mini","at":{"wall_ms":1800000001000,"n":8,"by":"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U"},"sig":"7YJ2DsmMrYxp5imjjI2vWlGyELJ0TqtyDN4hFICS5GbG_z68G0Ut_6znrcf2Bvl9LHzJs3WU2EOVygdDyhuoCg"}');
INSERT INTO household VALUES('device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/listen','5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U','{"key":"device/5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U/listen","value":["100.64.0.3"],"at":{"wall_ms":1800000001000,"n":9,"by":"5vI2pwtbs_fQmMqJksvtdnIlJYoWrMaUlid6yW56Z8U"},"sig":"PEgueQQ-wJoUMVIsLl15zPuikO_G0dl6Y6dwKfLJLasHnwD5M1IUs6EenYrtjout3pqycsHGv-h6PDfGxEuFDg"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/joined","value":{"kind":"iPad"},"at":{"wall_ms":1800000001000,"n":12,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"JlmTdnoNOBsjxL8e09NW2cjI8bRoOYnh8EZR0qIs8Yo7zZ1u_MdvLvE00nzD-T8ZUp5RIkWU3XyiuM83XWm0Cg"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/name','FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/name","value":"Tablet","at":{"wall_ms":1800000001000,"n":13,"by":"FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg"},"sig":"ypT6y4lwmo7L8XnlS33c8Fs0gyTi2NKfdsjLrcE6nfjao5suzWPpa2eHyR-mInxdk5CP41SqeBeARjcqT2BLCA"}');
INSERT INTO household VALUES('device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/label','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg/label","value":{"kind":"iPad","name":"Tablet"},"at":{"wall_ms":1800000001000,"n":13,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"6GrXqHx0cUDDbYxf8QVsnH_nuNQVxp1eNGF46Rvza968Nj0wPiDrrHaaYyVrgTwMsdNC3QCgAGrgIyWPaAptAw"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/joined','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/joined","value":{"kind":"iPhone"},"at":{"wall_ms":1800000001000,"n":10,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"GipLZ1P3uedaBzR9sdgrhUP5OTKx1bIHx-xM2CuSl_eWTVL5HkzcGfd6Ah064udetFFmegjRzKxysIwZbI35DQ"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/name','WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/name","value":"Pocket","at":{"wall_ms":1800000001000,"n":11,"by":"WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc"},"sig":"154DSAPtW6qcERiA3LYexqJLAA73AyfSd3LtCGW5cLJNJcOvYKMzbMyHx0X-MePZomvh5Ejk2fClyHk4SB2nAw"}');
INSERT INTO household VALUES('device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/label','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','{"key":"device/WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc/label","value":{"kind":"iPhone","name":"Pocket"},"at":{"wall_ms":1800000001000,"n":11,"by":"YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho"},"sig":"YRWMrgqih9gRDLV3PiLLArB7FG1X4jSI4TFpFv9kLQGxAj38M034smf-IUkz3eQTmxupKwY1a6uY6y4WuEFoAA"}');
CREATE TABLE household_members (
        device_id TEXT PRIMARY KEY,
        member TEXT NOT NULL UNIQUE
    ) STRICT;
CREATE TABLE household_links (
        mac_id TEXT PRIMARY KEY,
        member TEXT,
        link TEXT NOT NULL,
        joined_at INTEGER NOT NULL,
        last_ok INTEGER,
        offset_secs INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'ok'
    ) STRICT;
INSERT INTO household_links VALUES('ti8siUkRkt0vI781n5nvHg','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho','ro-sync://pair?v=1&mac=ti8siUkRkt0vI781n5nvHg&device=yFQc3jKqbdmLVRxXSg4CeQ&host=&ips=100.64.0.1&port=47821&secret=oBmCdvFXhZ3eeYTm9iGNNrB7iRb_ZuAtsl43oGGGgkE',1800000000,1800000002,0,'ok');
CREATE TABLE introductions (
        id TEXT PRIMARY KEY,
        a TEXT NOT NULL,
        b TEXT NOT NULL,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        UNIQUE (a, b)
    ) STRICT;
CREATE TABLE pair_secrets (
        device TEXT PRIMARY KEY,
        id TEXT NOT NULL,
        secret BLOB NOT NULL,
        introduced_by TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
INSERT INTO pair_secrets VALUES('FAiMNtM2MiYfVjpAmbLHnV0PBM28JrWbK-lEKJKdCjg','2RGOeoD9xfE_N9iXRHXCvA',x'9e6e5ecac9faf30350ee4eefb3c9f6bfb0cfd0ea595c4e9fcb7f8d33808ec9cc','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho',1800000002);
INSERT INTO pair_secrets VALUES('WoL1lM8l43u4z-VNF_d2gPjTcHfMIqMKdr2e6IrWMNc','B4PBDJhC6G9Tkp6JLuOoCw',x'3e0d78f47f0bbde54ee76ae6193015e213a5d2be8374a0a0af55cb254b4ea97c','YblBkubwLtUmXiUSOLjlwPn3YtumybDf0CV0Hai_Bho',1800000002);
COMMIT;
PRAGMA user_version=4;
