"""Power BI files and local projects use the existing document and passage APIs."""

import hashlib
import io
import json
import zipfile

import doctwill
import pytest


def report():
    visual = {
        "visualType": "card",
        "projections": {"Values": [{"queryRef": "Store.Quantity"}]},
        "vcObjects": {"title": [{"properties": {"text": {"expr": {"Literal": {"Value": "'By store'"}}}}}]},
    }
    config = json.dumps({"singleVisual": visual})
    return {
        "sections": [
            {"displayName": "Private page", "config": '{"visibility":1}'},
            {"displayName": "Purchases", "ordinal": 1, "visualContainers": [{"config": config}]},
        ]
    }


def package(*, label=False):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Version", "1.25".encode("utf-16le"))
        archive.writestr("Report/Layout", json.dumps(report()).encode("utf-16le"))
        archive.writestr("DataModel", b"Private binary bytes")
        if label:
            archive.writestr(
                "docProps/custom.xml", '<Properties><p name="MSIP_Label_x_Enabled">true</p></Properties>'
            )
    return data.getvalue()


def test_one_report_retains_page_evidence_and_omits_protected_data(tmp_path):
    data = package()
    path = tmp_path / "report.zip"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert doc.metadata["format"] == "pbix"
    assert doc.metadata["sha256"] == hashlib.sha256(data).hexdigest()
    assert "By store" in doc.content and "Store.Quantity" in doc.content
    assert "Private" not in str(doc.to_dict())
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    assert item.hidden_content["pages"] == 1
    assert any("binary" in message for message in item.warnings)
    packets = [packet for _, packet in item.records()]
    assert any("By store" in p["text"] for p in packets)
    assert any(e.get("page") == 2 for p in packets for e in p["evidence"])
    assert "Private" not in str(packets)
    with pytest.warns(doctwill.DocumentWarning):
        assert doctwill.convert(data) == doc.content
    with pytest.warns(doctwill.DocumentWarning):
        chunks = doctwill.convert(data, to="chunks")
    assert any("Store.Quantity" in c["text"] for c in chunks)
    marked = doctwill.load_bytes("marked.pbix", package(label=True))
    assert marked.content == doc.content
    assert marked.metadata["sensitivity_label"] == "x"


def test_a_project_has_one_digest_and_no_separate_members(tmp_path):
    entry = tmp_path / "Town.pbip"
    entry.write_text('{"version":"1.0","artifacts":[{"report":{"path":"Town.Report"}}]}')
    folder = tmp_path / "Town.Report"
    folder.mkdir()
    (folder / "definition.pbir").write_text(
        '{"datasetReference":{"byPath":{"path":"../Town.SemanticModel"}}}'
    )
    (folder / "report.json").write_text(json.dumps(report()))
    model = tmp_path / "Town.SemanticModel" / "definition"
    (model / "tables").mkdir(parents=True)
    (model / "roles").mkdir()
    (model / "roles" / "role.tmdl").write_text("role Private\n")
    (model / "tables" / "Store.tmdl").write_text(
        "table Store\n\tcolumn Units\n\t\tdataType: int64\n"
        "\tmeasure Quantity = SUM(Store[Units])\n\tcolumn Private\n\t\tisHidden\n"
    )
    doc = doctwill.load(entry)
    assert doc.metadata["format"] == "pbip"
    assert doc.metadata["powerbi_model"]["measure_count"] == 1
    assert "Private" not in str(doc.to_dict())
    assert doctwill.convert(entry) == doc.content
    for source in [entry, [entry], tmp_path]:
        (item,) = doctwill.ingest(source)
        assert item.format == "pbip"
        assert item.sha256 == doc.metadata["sha256"]
        assert "Private" not in str(item.chunks)
        assert any("SUM(Store[Units])" in p["text"] and p["category"] == "program" for p in item.chunks)
        assert not any("By store" in p["text"] and "Column · Units" in p["text"] for p in item.chunks)
    chunks = doctwill.convert(entry, to="chunks")
    assert any("SUM(Store[Units])" in c["text"] for c in chunks)


def test_template_binds_only_visible_mashup_queries_and_checks_inner_expansion():
    query = "SELECT * FROM [Products]"
    model = {
        "tables": [
            {"name": "Products", "partitions": [{"source": {"query": query, "dataSource": "local"}}]},
            {"name": "Private", "isHidden": True},
        ],
        "dataSources": [
            {"name": "local", "connectionString": "Provider=Microsoft.PowerBI.OleDb;Location=Products"}
        ],
    }
    inner = io.BytesIO()
    with zipfile.ZipFile(inner, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(
            "Formulas/Section1.m",
            'section Section1;\nshared Products = let Source = File.Contents("sales;orders.csv") in Source;'
            '\nshared Private = "Private";\nshared Staging = "Private";',
        )
        archive.writestr("Config/Package.xml", "x" * 50_000)
    parts = inner.getvalue()
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("Version", "1.12".encode("utf-16le"))
        archive.writestr("DataModelSchema", json.dumps({"model": model}).encode("utf-16le"))
        archive.writestr("Report/Layout", json.dumps(report()).encode("utf-16le"))
        archive.writestr("DataMashup", bytes(4) + len(parts).to_bytes(4, "little") + parts)
    data = buffer.getvalue()
    doc = doctwill.load_bytes("", data)
    assert "sales;orders.csv" in doc.content
    assert "Private" not in str(doc.to_dict())
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes("", data, max_archive_bytes=len(data) + 10)


def test_pbir_entry_opens_only_a_local_report_or_an_inert_connection(tmp_path):
    root = tmp_path / "View.Report"
    root.mkdir()
    entry = root / "definition.pbir"
    connection = {"connectionString": "Data Source=local.server;Password=Private;Initial Catalog=Town"}
    data = json.dumps({"version": "4.0", "datasetReference": {"byConnection": connection}})
    entry.write_text(data)
    (root / "report.json").write_text(json.dumps(report()))
    doc = doctwill.load(entry)
    assert "By store" in doc.content and "local.server" in doc.content
    assert "Private" not in str(doc.to_dict())
    assert doc.metadata["format"] == "pbir"
    (item,) = doctwill.ingest(entry)
    assert item.sha256 == doc.metadata["sha256"]
    assert item.status == "partial"
    with pytest.warns(doctwill.DocumentWarning):
        assert any("By store" in c["text"] for c in doctwill.convert(entry, to="chunks"))
    detached = doctwill.load_bytes("definition.pbir", data.encode())
    assert "Private" not in str(detached.to_dict())
    assert "By store" not in detached.content
    assert "local.server" in detached.content


def model_package(database, *, padding=False):
    """Make the backup directory and storage mapping, with no external fixture."""
    header = (
        "<BackupLog><BackupRestoreSyncVersion>140</BackupRestoreSyncVersion>"
        "<EncryptionFlag>false</EncryptionFlag><ApplyCompression>false</ApplyCompression>"
    )
    log = (
        "<BackupLog><FileGroups><FileGroup><FileList><BackupFile>"
        "<Path>test.db\\metadata.sqlitedb</Path><StoragePath>ID</StoragePath>"
        f"<Size>{len(database)}</Size></BackupFile></FileList></FileGroup></FileGroups></BackupLog>"
    ).encode("utf-16")
    directory = "<VirtualDirectory>"
    offset = 4096
    parts = [("ID", database), ("LOG", log)]
    if padding:
        parts.insert(0, ("empty", b""))
    for key, data in parts:
        directory += (
            f"<BackupFile><Path>{key}</Path><Size>{len(data)}</Size>"
            f"<m_cbOffsetHeader>{offset}</m_cbOffsetHeader><Delete>false</Delete></BackupFile>"
        )
        offset += len(data)
    directory = (directory + "</VirtualDirectory>").encode()
    header = (
        "STREAM_STORAGE_SIGNATURE_)!@#$%^&*("
        f"{header}<m_cbOffsetHeader>{offset}</m_cbOffsetHeader><DataSize>{len(directory)}</DataSize>"
        f"<Files>{len(parts)}</Files><m_cbOffsetData>4096</m_cbOffsetData></BackupLog>"
    ).encode("utf-16")
    return header.ljust(4096, b"\0") + database + log + directory


def saved_model(raw):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("Version", "1.30".encode("utf-16le"))
        z.writestr("Report/Layout", json.dumps(report()).encode("utf-16le"))
        z.writestr("DataModel", raw)
    return buf.getvalue()


def test_binary_catalogue_with_overflow_and_hidden_model_objects(tmp_path):
    import sqlite3

    path = tmp_path / "generated.db"
    with sqlite3.connect(path) as db:
        db.executescript("""
            PRAGMA page_size = 512;
            CREATE TABLE [Table] (ID INTEGER PRIMARY KEY, Name TEXT, IsHidden INTEGER, SystemFlags INTEGER);
            INSERT INTO [Table] VALUES (1,'Store',0,0),(2,'Private',1,0),(3,'Region',0,0);
            INSERT INTO [Table] VALUES (4,'Private internal',1,1);
            CREATE TABLE [Column] (ID INTEGER PRIMARY KEY, TableID INTEGER, ExplicitName TEXT,
                ExplicitDataType INTEGER, IsHidden INTEGER, FormatString TEXT);
            INSERT INTO [Column] VALUES (4,1,'Units',6,0,'0'),(5,1,'Private',2,1,''),(6,3,'ID',6,0,'');
            CREATE TABLE Measure (ID INTEGER PRIMARY KEY, TableID INTEGER, Name TEXT, Expression TEXT,
                FormatString TEXT, IsHidden INTEGER);
            INSERT INTO Measure VALUES (7,2,'Private','Private','',0),(8,1,'Private','Private','',1);
            CREATE TABLE Relationship (FromTableID INTEGER,FromColumnID INTEGER,ToTableID INTEGER,
                ToColumnID INTEGER,IsActive INTEGER);
            INSERT INTO Relationship VALUES(1,4,3,6,1),(1,5,3,6,1);
            CREATE TABLE Partition (TableID INTEGER,Type INTEGER,QueryDefinition TEXT);
            INSERT INTO Partition VALUES(1,4,'File.Contents("source.csv")');
            CREATE TABLE Role (Name TEXT);
            INSERT INTO Role VALUES('Private');
        """)
        expression = "SUM(Store[Units])" + " + 1" * 600
        db.execute("INSERT INTO Measure VALUES(9,1,'Quantity',?,'#,##0',0)", (expression,))
        db.executemany("INSERT INTO [Column] VALUES(?,1,?,2,0,'')", [(i, f"A{i}") for i in range(10, 100)])
        for obj, text in (
            ("Table", "Daily sales"),
            ("Column", "Boxes per order"),
            ("Measure", "Quantity sold"),
        ):
            db.execute(f"ALTER TABLE [{obj}] ADD COLUMN Description TEXT")
            db.execute(
                f"UPDATE [{obj}] SET Description = CASE WHEN IsHidden THEN 'Private' ELSE ? END", (text,)
            )
    raw = model_package(path.read_bytes())
    data = saved_model(fixed_xpress(raw))
    doc = doctwill.load_bytes("model.pbix", data)
    assert expression in doc.content
    assert all(s in doc.content for s in ["Daily sales", "Boxes per order", "Quantity sold"])
    assert "Private" not in str(doc.to_dict())
    assert "source.csv" in doc.content and "Store.Units → Region.ID" in doc.content
    model = doc.metadata["powerbi_model"]
    assert len(model["tables"]) == 2 and model["measure_count"] == 1
    assert model["tables"][0]["measures"][0]["format"] == "#,##0"
    assert doc.metadata["hidden_content"]["roles"] == 1
    assert doc.metadata["hidden_content"]["tables"] == 1
    (item,) = doctwill.ingest(data)
    assert any(p["category"] == "program" and "SUM(Store[Units])" in p["text"] for p in item.chunks)


def test_formula_indentation_after_empty_lines_is_part_of_the_code():
    dax = 'VAR Label = "Line one\n\n    Line two"\n\n    RETURN Label'
    query = "let\n\n\tUnits = 3\n\nin Units"
    table = {
        "name": "Rates",
        "measures": [{"name": "Label", "expression": dax}],
        "partitions": [{"source": {"type": "m", "expression": query}}],
    }
    doc = doctwill.load_bytes("model.bim", json.dumps({"model": {"tables": [table]}}).encode())
    assert dax in doc.content
    assert query in doc.content


def test_credential_checks_allow_formatting_and_filter_parameters():
    expressions = [
        ("Style", '-- Design tokens\nRETURN "animation: signatureFadeOut"'),
        ("Filter", '"https://example.invalid/report?filter=" & [Region]'),
        ("Font", '"https://example.invalid/font?family=Regular&display=swap"'),
        ("Signature", '"https://example.invalid/api?signature=Private"'),
        ("Nested key", '"https://example.invalid/api?other=Private"'),
    ]
    table = {
        "name": "Rates",
        "measures": [{"name": name, "expression": expr} for name, expr in expressions],
        "partitions": [{"source": {"type": "m", "expression": 'Source{[Signature="table"]}[Data]'}}],
    }
    doc = doctwill.load_bytes("model.bim", json.dumps({"model": {"tables": [table]}}).encode())
    for _, expr in expressions[:3]:
        assert expr in doc.content
    assert "Private" not in str(doc.to_dict())
    assert 'Signature="table"' in doc.content


def fixed_xpress(data, *, index=0, size=None):
    """Emit the fixed-table literal subset for a generated storage stream."""
    import struct

    # Two three-bit fixed-table tags, then nine-bit canonical literals.
    bits = "".join(f"{b:09b}" for b in data)
    size = size or len(data)
    count = size * 9 + 262
    bits = "000000" + bits + "0" * (-count % 8)
    payload = bytes(int(bits[i : i + 8][::-1], 2) for i in range(0, len(bits), 8))
    payload = payload.ljust((count - 256 + 7) // 8, b"\0")
    header = struct.pack("<7I", 0x4E86D72A, size, count, 6 + (6 << 13), 0, 11, index)
    crc = 0xFFFFFFFF
    for byte in header:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0x82F63B78 if crc & 1 else 0)
    marker = "This backup was created using XPress9 compression.\0".encode("utf-16le")
    return (
        (marker if index == 0 else b"")
        + struct.pack("<II", size, 32 + len(payload))
        + header
        + struct.pack("<I", ~crc & 0xFFFFFFFF)
        + payload
    )


def test_fixed_xpress_catalogue_and_exact_identifiers(tmp_path):
    import sqlite3

    target = tmp_path / "small.db"
    with sqlite3.connect(target) as conn:
        conn.executescript("""
            CREATE TABLE [Table] (ID INTEGER PRIMARY KEY, Name TEXT, IsHidden INTEGER);
            INSERT INTO [Table] VALUES (1,'Orders',0);
            CREATE TABLE [Column] (ID INTEGER PRIMARY KEY, TableID INTEGER, ExplicitName TEXT,
                ExplicitDataType INTEGER, IsHidden INTEGER);
            INSERT INTO [Column] VALUES (1,1,' Amount',8,0), (2,1,'Amount',6,0);
        """)
    clear = model_package(target.read_bytes())
    compressed = fixed_xpress(clear)
    data = saved_model(compressed)
    doc = doctwill.load_bytes("orders.pbix", data)
    fields = doc.metadata["powerbi_model"]["tables"][0]["columns"]
    assert [x["name"] for x in fields] == [" Amount", "Amount"]
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes("orders.pbix", data, max_archive_bytes=len(data) + 5)
    for bad in [compressed[:-1], compressed[:102] + b"\xff" * 4 + compressed[106:]]:
        try:
            broken = doctwill.load_bytes("damaged.pbix", saved_model(bad))
        except doctwill.LimitError:
            continue
        assert "powerbi_model" not in broken.metadata
        assert "Purchases" in broken.content
        assert any("decoded" in s for s in broken.warnings)
    encrypted = clear.replace("false".encode("utf-16le"), "true ".encode("utf-16le"), 1)
    with pytest.raises(doctwill.DocumentError, match="encrypted"):
        doctwill.load_bytes("locked.pbix", saved_model(fixed_xpress(encrypted)))


def test_large_binary_part_obeys_the_loader_budget(tmp_path):
    import sqlite3

    target = tmp_path / "large.db"
    with sqlite3.connect(target) as conn:
        conn.executescript("""
            CREATE TABLE [Table] (ID INTEGER PRIMARY KEY, Name TEXT, IsHidden INTEGER);
            INSERT INTO [Table] VALUES (1,'Orders',0);
            CREATE TABLE [Column] (ID INTEGER PRIMARY KEY, TableID INTEGER, ExplicitName TEXT,
                ExplicitDataType INTEGER, IsHidden INTEGER);
            INSERT INTO [Column] VALUES (1,1,'Amount',8,0);
        """)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Version", "1.30".encode("utf-16le"))
        z.writestr("Report/Layout", json.dumps(report()).encode("utf-16le"))
        with z.open("DataModel", "w") as part:
            part.write(fixed_xpress(model_package(target.read_bytes()), size=2 << 20))
            for i in range(1, 16):
                part.write(fixed_xpress(b"", index=i, size=2 << 20))
    doc = doctwill.load_bytes("large.pbix", buf.getvalue())
    assert doc.metadata["powerbi_model"]["tables"][0]["name"] == "Orders"
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes("large.pbix", buf.getvalue(), max_archive_bytes=32 << 20)


def stored_report(
    tmp_path,
    *,
    damaged=False,
    count=3,
    wrong_owner=False,
    null_page=None,
    calculated=False,
    entered=False,
    spare=0,
    change=None,
    sync_version=140,
):
    """A synthetic hybrid segment and one mixed-script dictionary, MS-XLDM §§2.3 and 2.7."""
    import sqlite3
    import struct

    def pack(fmt, *values):
        return struct.pack("<" + fmt, *values)

    dbpath = tmp_path / f"cells-{damaged}-{count}.db"
    with sqlite3.connect(dbpath) as db:
        db.executescript("""
            CREATE TABLE [Table](ID INTEGER PRIMARY KEY, Name TEXT, IsHidden INTEGER);
            INSERT INTO [Table] VALUES(1,'Orders',0);
            CREATE TABLE [Column](ID INTEGER PRIMARY KEY, TableID INTEGER, ExplicitName TEXT,
                ExplicitDataType INTEGER, IsHidden INTEGER, ColumnStorageID INTEGER);
            INSERT INTO [Column] VALUES(1,1,'Item',2,0,1),(2,1,'Amount',10,0,2),(3,1,'Private',2,1,3);
            CREATE TABLE Partition(ID INTEGER PRIMARY KEY, TableID INTEGER, Type INTEGER, Mode INTEGER,
                QueryDefinition TEXT, PartitionStorageID INTEGER);
            INSERT INTO Partition VALUES(1,1,4,0,'File.Contents("orders.xlsx")',1);
            CREATE TABLE PartitionStorage(ID INTEGER PRIMARY KEY, PartitionID INTEGER, SegmentMapStorageID INTEGER);
            INSERT INTO PartitionStorage VALUES(1,1,1);
            CREATE TABLE SegmentMapStorage(ID INTEGER PRIMARY KEY, PartitionStorageID INTEGER,
                RecordCount INTEGER, SegmentCount INTEGER, RecordsPerSegment INTEGER);
            CREATE TABLE ColumnStorage(ID INTEGER PRIMARY KEY,ColumnID INTEGER,DictionaryStorageID INTEGER);
            INSERT INTO ColumnStorage VALUES(1,1,1),(2,2,2);
            CREATE TABLE ColumnPartitionStorage(ID INTEGER PRIMARY KEY, ColumnStorageID INTEGER,
                PartitionStorageID INTEGER, SegmentStorageID INTEGER, StorageFileID INTEGER);
            INSERT INTO ColumnPartitionStorage VALUES(1,1,1,1,1),(2,2,1,2,4);
            CREATE TABLE SegmentStorage(ID INTEGER PRIMARY KEY,ColumnPartitionStorageID INTEGER,
                SegmentCount INTEGER,StorageFileID INTEGER);
            CREATE TABLE DictionaryStorage(ID INTEGER PRIMARY KEY,ColumnStorageID INTEGER,Type INTEGER,
                DataType INTEGER,BaseId INTEGER,Magnitude REAL,StorageFileID INTEGER);
            INSERT INTO DictionaryStorage VALUES(1,1,1,2,2,0,3),(2,2,1,6,2,0,6);
            ALTER TABLE [Column] ADD COLUMN State INTEGER;
            ALTER TABLE Partition ADD COLUMN State INTEGER;
            ALTER TABLE ColumnPartitionStorage ADD COLUMN State INTEGER;
            ALTER TABLE DictionaryStorage ADD COLUMN LastId INTEGER;
            ALTER TABLE DictionaryStorage ADD COLUMN DictionaryFlags INTEGER;
            ALTER TABLE ColumnStorage ADD COLUMN Statistics_MinDataID INTEGER;
            UPDATE [Column] SET State=1;
            UPDATE Partition SET State=1;
            UPDATE ColumnPartitionStorage SET State=1;
            UPDATE ColumnStorage SET Statistics_MinDataID=3;
            UPDATE DictionaryStorage SET LastId=4, DictionaryFlags=CASE WHEN ID=1 THEN 3 ELSE 0 END;
            CREATE TABLE StorageFile(ID INTEGER PRIMARY KEY,FileName TEXT,OwnerID INTEGER, OwnerType INTEGER);
            CREATE TABLE Role(Name TEXT);
            INSERT INTO Role VALUES('Private role');
            CREATE TABLE TablePermission(Name TEXT);
            INSERT INTO TablePermission VALUES('Private rule');
        """)
        if entered:
            db.execute("DELETE FROM TablePermission")
            db.execute("UPDATE Partition SET QueryDefinition='Table.FromRows({{1, 2}, {3, 4}, {5, 6}})'")
        if calculated:
            db.execute("UPDATE Partition SET Type=2, QueryDefinition='GENERATESERIES(1, 3)'")
        size = min(count, 16384)
        segments = [min(size, count - i) for i in range(0, count, size)]
        db.execute("INSERT INTO SegmentMapStorage VALUES(1,1,?,?,?)", (count, len(segments), size))
        db.execute("ALTER TABLE SegmentMapStorage ADD COLUMN Type INTEGER")
        db.execute("UPDATE SegmentMapStorage SET Type = CASE WHEN SegmentCount = 1 THEN 3 ELSE 1 END")
        if change:
            db.executescript(change)
        db.executemany(
            "INSERT INTO SegmentStorage VALUES(?,?,?,?)", [(1, 1, len(segments), 2), (2, 2, len(segments), 5)]
        )
        files = {}
        for index, col in enumerate(["Item", "Amount"]):
            meta = b"<1:CP\0" + pack("Q", len(segments))
            data = b""
            for n in segments:
                runs = 16
                bits = 2
                words = [
                    sum(((i + j) % 3) << (j * bits) for j in range(min(32, n - i))) for i in range(0, n, 32)
                ]
                data += pack("QiI", runs, -1, n) + bytes(120)
                data += pack("Q", len(words)) + b"".join(pack("Q", word) for word in words)
                cs = bytearray(160)
                cs[:6] = b"<1:CS\0"
                cs[6:14] = pack("Q", n)
                cs[22:30] = pack("II", 703066, 703030 + bits)
                cs[38:54] = pack("QQ", 32, 4)
                cs[55:59] = pack("I", 2)
                cs[59:65] = b"<1:SS\0"
                cs[73:85] = pack("III", 3, 4, 2)
                cs[93:101] = pack("Q", n)
                cs[101] = 1
                cs[110:118] = pack("Q", 1)
                cs[118:124] = b"SS:1>\0"
                cs[124] = 1
                cs[125:131] = b"<1:CS\0"
                cs[131:139] = pack("Q", n)
                cs[148:] = b"CS:1>\0CS:1>\0"
                meta += cs
            files[col + ".idf"] = data[:-1] if damaged and index == 0 else data
            files[col + ".idfmeta"] = meta + b"CP:1>\0"
            if not index and isinstance(null_page, tuple):
                first, second = [(s + "\0").encode("utf-16le") for s in null_page]
                raw = first + second
                dic = pack("I", 2) + bytes(24) + pack("QBQQ", 2, 0, 4, 1)
                dic += pack("QBQQBI", 0, 1, 0, 2, 0, 0xAABBCCDD)
                dic += pack("QQQ", spare, len(raw) // 2, len(raw) + spare * 2) + raw + bytes(spare * 2)
                dic += pack("IQIQQ", 0xABCDABCD, 2, 8, 0, len(first) // 2)
            elif not index:
                # Full 8-bit canonical alphabet. Mixed Unicode bytes are read as MSB-first
                # words stored little endian. First entry is a real empty string.
                raw = "台北 / 日本 / مصر / A".encode("utf-16le")
                stream = b"".join(raw[i : i + 2][::-1] for i in range(0, len(raw), 2))
                dic = pack("I", 2) + bytes(24) + pack("QBQQ", 2, 1, len(raw) // 2, 1)
                dic += pack("QBQQBI", 1, int(null_page == "compressed"), 0, 2, 1, 0xAABBCCDD)
                dic += pack("IIQI", len(raw) * 8, 703122, len(raw), 8) + b"\x88" * 128
                dic += pack("Q", len(stream)) + stream + pack("IQI", 0xABCDABCD, 2, 8) + bytes(16)
            else:
                dic = bytes(28) + pack("QIqq", 2, 8, -12345, 9007199254740993)
            files[col + ".dictionary"] = dic
        db.executemany(
            "INSERT INTO StorageFile VALUES(?,?,?,?)",
            [
                (i + 1, name, 3 if wrong_owner and i == 0 else i // 3 + 1, (23, 24, 22)[i % 3])
                for i, name in enumerate(files)
            ],
        )
    files["metadata.sqlitedb"] = dbpath.read_bytes()
    files["LOG"] = (
        "<BackupLog><FileGroups><FileGroup><FileList>"
        + "".join(
            f"<BackupFile><Path>local\\{k}</Path><StoragePath>{k}</StoragePath><Size>{len(v)}</Size></BackupFile>"
            for k, v in files.items()
        )
        + "</FileList></FileGroup></FileGroups></BackupLog>"
    ).encode("utf-16")
    directory = "<VirtualDirectory>"
    offset = 4096
    for key, data in files.items():
        directory += (
            f"<BackupFile><Path>{key}</Path><Size>{len(data)}</Size>"
            f"<m_cbOffsetHeader>{offset}</m_cbOffsetHeader><Delete>false</Delete></BackupFile>"
        )
        offset += len(data)
    directory = (directory + "</VirtualDirectory>").encode()
    header = (
        "STREAM_STORAGE_SIGNATURE_)!@#$%^&*(<BackupLog><EncryptionFlag>false</EncryptionFlag>"
        f"<BackupRestoreSyncVersion>{sync_version}</BackupRestoreSyncVersion>"
        f"<ApplyCompression>false</ApplyCompression><m_cbOffsetHeader>{offset}</m_cbOffsetHeader>"
        f"<DataSize>{len(directory)}</DataSize><Files>{len(files)}</Files>"
        "<m_cbOffsetData>4096</m_cbOffsetData></BackupLog>"
    ).encode("utf-16")
    target = tmp_path / "rows.pbix"
    target.write_bytes(
        saved_model(fixed_xpress(header.ljust(4096, b"\0") + b"".join(files.values()) + directory))
    )
    return target


def test_visible_model_rows_and_passages(tmp_path):
    path = stored_report(tmp_path)
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.tables[0]["headers"] == ["Item", "Amount"]
    assert doc.tables[0]["rows"] == 4
    assert "Private" not in str(doc.to_dict())
    assert "台北 / 日本 / مصر / A" in doc.content
    assert any("permission" in msg for msg in doc.warnings)
    rows = list(doctwill.Loader().rows(path, table="Orders"))
    assert rows == [
        ["Item", "Amount"],
        [None, None],
        ["", "-1.2345"],
        ["台北 / 日本 / مصر / A", "900719925474.0993"],
    ]
    (item,) = doctwill.ingest(path)
    assert any("Item" in p["text"] and "Amount" in p["text"] and "-1.2345" in p["text"] for p in item.chunks)


def test_stored_rows_count_omissions_and_stream_across_segments(tmp_path):
    path = stored_report(tmp_path, count=16387)
    doc = doctwill.load(path, max_cells=6)
    assert doc.tables[0]["rows"] == 3
    assert doc.metadata["powerbi_model"]["tables"][0]["row_count"] == 16387
    assert any("16385" in warning and "Orders" in warning for warning in doc.warnings)
    stream = doctwill.Loader().rows(path)
    assert next(stream) == ["Item", "Amount"]
    for _ in range(16384):
        next(stream)
    assert next(stream) == [None, None]
    assert len(list(stream)) == 2


def test_malformed_column_is_omitted_whole(tmp_path):
    path = stored_report(tmp_path, damaged=True)
    doc = doctwill.load(path)
    assert doc.tables[0]["headers"] == ["Amount"]
    assert doc.metadata["powerbi_model"]["tables"][0]["row_count"] == 3
    assert any("Orders" in w and "Item" in w for w in doc.warnings)


def test_null_on_a_flagged_dictionary_page_is_not_empty_text(tmp_path):
    path = stored_report(tmp_path, null_page=("ABC", ""))
    assert [r[0] for r in doctwill.Loader().rows(path)] == ["Item", None, "ABC", None]
    doc = doctwill.load(path, include_table_cells=True)
    assert [c["row"] for c in doc.tables[0]["cells"] if c["column"] == 1] == [1, 3]


@pytest.mark.parametrize("page", [("", ""), ("A", "B"), "compressed"])
def test_unverified_null_page_omits_its_column(tmp_path, page):
    path = stored_report(tmp_path, null_page=page)
    doc = doctwill.load(path)
    assert doc.tables[0]["headers"] == ["Amount"]
    assert any("Orders[Item]" in w for w in doc.warnings)


@pytest.mark.parametrize("sync_version", [141, ""])
def test_unverified_backup_version_keeps_pages_and_catalogue_without_rows(tmp_path, sync_version):
    path = stored_report(tmp_path, sync_version=sync_version)
    doc = doctwill.load(path)
    assert not doc.tables and "台北" not in doc.content
    assert "Purchases" in doc.content and "orders.xlsx" in doc.content
    table = doc.metadata["powerbi_model"]["tables"][0]
    assert table["name"] == "Orders" and table["row_count"] == 3 and table["rows_read"] == 0
    assert any("BackupRestoreSyncVersion" in w and "140" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and not any(p["kind"] == "table" for p in item.chunks)
    with pytest.raises(doctwill.DocumentError, match="BackupRestoreSyncVersion"):
        doctwill.Loader().rows(path, table="Orders")


def test_new_version_relies_on_verified_storage_layout(tmp_path):
    path = stored_report(tmp_path)
    data = io.BytesIO()
    with zipfile.ZipFile(path) as z, zipfile.ZipFile(data, "w") as saved:
        for part in z.namelist():
            saved.writestr(part, "9.99".encode("utf-16le") if part == "Version" else z.read(part))
    doc = doctwill.load_bytes("future.pbix", data.getvalue())
    assert doc.metadata["powerbi_version"] == "9.99"
    assert doc.metadata["powerbi_model"]["tables"][0]["row_count"] == 3
    assert doc.tables[0]["headers"] == ["Item", "Amount"]
    assert "台北" in doc.content


def test_stream_warnings_outlive_iteration_and_passages_keep_the_table_name(tmp_path):
    path = stored_report(tmp_path, count=30)
    stream = doctwill.Loader().rows(path)
    assert len(list(stream)) == 31
    assert any("permissions" in w for w in stream.warnings)
    (item,) = doctwill.ingest(path, chunk_size=128)
    passages = [p for p in item.chunks if p["kind"] == "table"]
    assert len(passages) > 1
    assert all("Orders" in p["text"] and "Amount" in p["text"] for p in passages)
    assert all(p["evidence"][0]["sheet"] == "Orders" for p in passages)
    views = [text for text, p in item.records() if p["kind"] == "table"]
    assert views[0].startswith("Stored data · Orders")
    assert all("Stored data · Orders" not in v and "Amount" in v for v in views[1:])


def test_unrelated_storage_is_never_a_visible_column(tmp_path):
    path = stored_report(tmp_path, wrong_owner=True)
    doc = doctwill.load(path)
    assert doc.tables[0]["headers"] == ["Amount"]
    assert "台北" not in doc.content
    assert any("Orders[Item]" in w for w in doc.warnings)
    with pytest.raises(doctwill.DocumentError):
        doctwill.Loader().rows(path, table="Private")


def test_legacy_visual_display_and_hidden_ancestors_stay_out_of_every_view():
    def item(name, parent=None, *, group=None, mode=None):
        config = {"name": name, "layouts": [{"id": 0, "position": {}}]}
        if parent:
            config["parentGroupName"] = parent
        if group is not None:
            config["singleVisualGroup"] = {"isHidden": group}
        else:
            visual = {
                "visualType": "textbox",
                "projections": {"Values": [{"queryRef": name + ".Quantity"}]},
                "objects": {
                    "general": [{"properties": {"paragraphs": [{"textRuns": [{"value": name + " text"}]}]}}]
                },
                "vcObjects": {
                    "title": [{"properties": {"text": {"expr": {"Literal": {"Value": f"'{name} title'"}}}}}]
                },
            }
            if mode:
                visual["display"] = {"mode": mode}
                visual["sensitivityLabel"] = "Withheld visual label"
            config["singleVisual"] = visual
        return {"config": json.dumps(config)}

    layout = {
        "config": {"bookmarks": [{"displayName": "Withheld bookmark", "sensitivityLabel": "Withheld"}]},
        "sections": [
            {
                "displayName": "Overview",
                "visualContainers": [
                    item("WithheldDraft", mode="hidden"),
                    item("WithheldChild", "nested"),
                    item("WithheldSibling", "panel"),
                    item("nested", "panel", group=False),
                    item("panel", group=True),
                    item("Open", "shown", mode="visible"),
                    item("shown", group=False),
                    item("Plain"),
                ],
            }
        ],
    }
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("Version", "1.28".encode("utf-16le"))
        z.writestr("Report/Layout", json.dumps(layout).encode("utf-16le"))
    data = buf.getvalue()
    doc = doctwill.load_bytes("report.pbix", data)
    assert "Withheld" not in str(doc.to_dict())
    assert doc.metadata["powerbi_visuals"] == 2
    assert doc.metadata["hidden_content"]["shapes"] == 3
    assert "Open title" in doc.content and "Plain text" in doc.content
    (item,) = doctwill.ingest(data)
    assert item.hidden_content["shapes"] == 3
    assert "Withheld" not in str(list(item.records()))
    assert "Withheld" not in str(doctwill.convert(data, to="chunks"))


def project_parts(stem="North", *, descriptor=True):
    folder = f"{stem}.Report"
    model = f"{stem}.SemanticModel"
    parts = {
        f"{folder}/definition.pbir": json.dumps({"datasetReference": {"byPath": {"path": f"../{model}"}}}),
        f"{folder}/report.json": json.dumps(report()),
        f"{folder}/.pbi/localSettings.json": '{"Private":1}',
        f"{folder}/definition/bookmarks/bookmarks.json": '{"Private":1}',
        f"{model}/definition/model.tmdl": "model Model\n",
        f"{model}/definition/tables/Store.tmdl": "table Store\n\tcolumn Sales\n\t\tdataType: decimal\n",
        f"{model}/definition/roles/Private.tmdl": "role Private\n",
    }
    if descriptor:
        parts[f"{stem}.pbip"] = json.dumps({"artifacts": [{"report": {"path": folder}}]})
    return parts


@pytest.mark.parametrize(
    "prefix,second,readme", [("", False, True), ("repo-main/", False, True), ("", True, False)]
)
def test_archives_keep_project_boundaries(tmp_path, prefix, second, readme):
    parts = project_parts()
    if second:
        parts.update(project_parts("South"))
    if readme:
        parts["readme.md"] = "# Welcome"
    path = tmp_path / "source.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for key, value in parts.items():
            z.writestr(prefix + key, value)
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load(path)
    docs = list(doctwill.ingest(path))
    expected = {prefix + "North.pbip", prefix + ("South.pbip" if second else "readme.md")}
    assert {d.path for d in docs} == expected
    assert "Private" not in str(docs)
    for d in docs:
        assert d.status == "ok"
        if d.format == "pbip":
            assert "Store" in str(d.chunks) and "By store" in str(d.chunks)
        else:
            assert "Welcome" in str(d.chunks)


@pytest.mark.parametrize("suffix", ["SemanticModel", "Dataset"])
def test_fabric_folder_walk_groups_reports_and_standalone_models(tmp_path, suffix):
    parts = project_parts(descriptor=False)
    for name, data in parts.items():
        target = tmp_path / name.replace(".SemanticModel", "." + suffix)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(data.replace(".SemanticModel", "." + suffix))
    model = tmp_path / f"North.{suffix}"
    report_dir = tmp_path / "North.Report"
    for root in (tmp_path, report_dir, model):
        docs = list(doctwill.ingest(root))
        assert len(docs) == 1 and docs[0].status == "ok"
        assert "Private" not in str(docs)
        assert "Column · Sales" in str(docs[0].chunks)
        assert ("By store" in str(docs[0].chunks)) == (root != model)
    extra = tmp_path / f"Other.{suffix}"
    extra.mkdir()
    (extra / "model.bim").write_text('{"model":{"tables":[{"name":"Extra"}]}}')
    docs = list(doctwill.ingest(tmp_path))
    assert len(docs) == 2
    assert any("Extra" in str(d.chunks) for d in docs)


def test_archive_with_standalone_fabric_model(tmp_path):
    path = tmp_path / "git.zip"
    with zipfile.ZipFile(path, "w") as z:
        for name, text in project_parts(descriptor=False).items():
            if ".SemanticModel/" in name:
                z.writestr("repo-main/" + name, text)
        z.writestr("repo-main/readme.md", "# Overview")
    docs = list(doctwill.ingest(path))
    assert len(docs) == 2
    assert "Private" not in str(docs)
    assert any("Column · Sales" in str(d.chunks) for d in docs)


def test_visual_order_uses_page_coordinates_and_overlapping_rows():
    def visual(name, x, y, parent=None, *, group=False):
        config = {"name": name, "parentGroupName": parent}
        if group:
            config["singleVisualGroup"] = {}
        else:
            config["singleVisual"] = {"visualType": "card", "projections": {"Values": [{"queryRef": name}]}}
        return {"x": x, "y": y, "height": 80, "config": json.dumps(config)}

    visuals = [
        visual("Right", 400, 9),
        visual("Left", 10, 10),
        visual("Middle", 300, 300),
        visual("Outer", 100, 280, group=True),
        visual("Inner", 200, 250, "Outer", group=True),
        visual("Bottom", 0, 0, "Inner"),
        visual("BottomLeft", 150, 532),
    ]
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        z.writestr("Version", "1.28")
        z.writestr("Report/Layout", json.dumps({"sections": [{"visualContainers": visuals}]}))
    doc = doctwill.load_bytes("", data.getvalue())
    labels = [line.split(" · ")[-1] for line in doc.content.splitlines() if line.startswith("Values")]
    assert labels == ["Left", "Right", "Middle", "BottomLeft", "Bottom"]


def test_credential_parameters_are_withheld_even_inside_compound_names():
    def parameter(name, value):
        return {
            "name": name,
            "kind": "m",
            "expression": f'"{value}" meta [IsParameterQuery=true, Type="Text"]',
        }

    queries = [
        parameter(k, "Private")
        for k in (
            "Key",
            "SharedKey",
            "GitHubPAT",
            "SomethingTokenParam",
            "Service2Pwd",
            "Db_SAS",
            "clientSecret",
            "DataConnectionString",
            "AccountAuth",
            "Kennwort",
            "비밀번호",
            "数据库密码",
            "Пароль",
            "dbPw",
            "user pin",
        )
    ]
    queries.extend([parameter("Value", "Private983273246128360876"), parameter("Country", "Sweden")])
    measures = [
        {"name": "Kennwort", "expression": '"Private"'},
        {"name": "userPin", "expression": "983273"},
        {"name": "Pin count", "expression": "COUNTROWS(Pins)"},
        {"name": "Password rows", "expression": "7"},
    ]
    tables = [{"name": "Pins", "measures": measures}]
    data = json.dumps({"model": {"expressions": queries, "tables": tables}}).encode()
    doc = doctwill.load_bytes("model.bim", data)
    assert "Private" not in str(doc.to_dict()) and "983273" not in str(doc.to_dict())
    assert "Sweden" in doc.content and "COUNTROWS(Pins)" in doc.content
    assert any("withheld" in w for w in doc.warnings)


@pytest.mark.parametrize("calculated", [True, False])
def test_ingestion_has_a_per_table_row_budget_only_for_imports(tmp_path, calculated):
    path = stored_report(tmp_path, count=1003, calculated=calculated)
    assert doctwill.load(path).tables[0]["rows"] == 1004
    with pytest.warns(doctwill.DocumentWarning):
        full = doctwill.convert(path, to="chunks")
    assert max(c["packet"]["data"]["rows"][1] for c in full if c["packet"]["kind"] == "table") == 1004
    (doc,) = doctwill.ingest(path)
    packets = [p for p in doc.chunks if p["kind"] == "table"]
    if calculated:
        assert not packets
        assert any("GENERATESERIES" in p["text"] for p in doc.chunks)
    else:
        assert max(p["data"]["rows"][1] for p in packets) == 1001
        assert any("3 rows omitted" in w and "Loader.rows()" in w for w in doc.warnings)


def test_entered_data_is_distinct_from_withheld_credentials(tmp_path):
    path = stored_report(tmp_path, entered=True)
    doc = doctwill.load(path)
    assert "Table.FromRows" in doc.content and "{{1, 2}" not in doc.content
    assert not doc.warnings
    (item,) = doctwill.ingest(path)
    assert item.status == "ok"
    query = {"type": "m", "expression": '#table({"A"}, {{1}})'}
    definition = {"model": {"tables": [{"name": "T", "partitions": [{"source": query}]}]}}
    template = doctwill.load_bytes("plain.bim", json.dumps(definition).encode())
    assert any("entered data" in w for w in template.warnings)
    assert all("credentials" not in w for w in template.warnings)
    query["expression"] = 'Web.Contents("https://example.com/?token=Private")'
    protected = doctwill.load_bytes("plain.bim", json.dumps(definition).encode())
    assert any("credentials" in w for w in protected.warnings)
    assert all("entered data" not in w for w in protected.warnings)
    assert "Private" not in str(protected.to_dict())


@pytest.mark.parametrize("problem", ["external", "broken", "two"])
def test_one_bad_project_leaves_archive_siblings_readable(tmp_path, problem):
    path = tmp_path / "source.zip"
    other = {k: v for k, v in project_parts("Odd").items() if ".SemanticModel/" not in k}
    if problem == "broken":
        other = {"Odd.pbip": "text"}
    elif problem == "two":
        other["Odd.pbip"] = json.dumps(
            {"artifacts": [{"report": {"path": k}} for k in ["Odd.Report", "Another.Report"]]}
        )
    else:
        other["Odd.Report/definition.pbir"] = (
            '{"datasetReference":{"byPath":{"path":"../../Odd.SemanticModel"}}}'
        )
    with zipfile.ZipFile(path, "w") as z:
        for name, text in other.items():
            z.writestr("odd/" + name, text)
        for name, text in project_parts().items():
            z.writestr(name, text)
        z.writestr("readme.md", "# Overview")
    docs = {item.path: item for item in doctwill.ingest(path)}
    assert set(docs) == {"North.pbip", "odd/Odd.pbip", "readme.md"}
    odd = docs["odd/Odd.pbip"]
    if problem == "external":
        assert odd.status == "partial"
        assert "By store" in str(odd.chunks) and "Column · Sales" not in str(odd.chunks)
        assert any("sibling" in w for w in odd.warnings)
    else:
        assert odd.status == "failed"
    assert odd.warnings
    assert docs["North.pbip"].status == docs["readme.md"].status == "ok"
    assert "Private" not in str(docs)


def test_plain_layout_and_version_remain_an_archive(tmp_path):
    path = tmp_path / "reports.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Report/Layout", "plain text named Layout")
        z.writestr("Version", "2")
        z.writestr("summary.md", "# Overview")
    docs = list(doctwill.ingest(path))
    assert {d.path for d in docs} == {"Version", "Report/Layout", "summary.md"}


def test_row_spool_stores_ids_and_shares_the_document_budget(tmp_path):
    note = "x" * 8192
    path = stored_report(tmp_path, count=9000, null_page=(note, ""))
    loader = doctwill.Loader(max_archive_bytes=1 << 20)
    stream = loader.rows(path)
    assert next(stream) == ["Item", "Amount"]
    assert next(stream) == [None, None]
    assert next(stream) == [note, "-1.2345"]
    doc = doctwill.load(path, max_archive_bytes=1 << 20, max_cells=8)
    assert doc.tables[0]["headers"] == ["Item", "Amount"]
    with zipfile.ZipFile(path) as z:
        package_size = sum(part.file_size for part in z.infolist())
        model = z.read("DataModel")
        if model.startswith(b"T\x00h\x00"):
            package_size += int.from_bytes(model[102:106], "little")
    tight = doctwill.load(path, max_cells=8, max_archive_bytes=package_size + 9000 * 8)
    assert tight.tables[0]["headers"] == ["Item"]
    assert any("Orders[Amount]" in w and "max_archive_bytes" in w for w in tight.warnings)


def test_last_dictionary_string_ends_before_unused_characters(tmp_path):
    path = stored_report(tmp_path, null_page=("", "End"), spare=4)
    assert [r[0] for r in doctwill.Loader().rows(path)] == ["Item", None, None, "End"]


@pytest.mark.parametrize(
    "change",
    [
        "UPDATE [Column] SET State=4 WHERE ID=1",
        "UPDATE Partition SET State=3",
        "UPDATE ColumnPartitionStorage SET State=3 WHERE ID=1",
        "UPDATE DictionaryStorage SET BaseId=1 WHERE ID=1",
        "UPDATE DictionaryStorage SET LastId=5 WHERE ID=1",
        "UPDATE DictionaryStorage SET DictionaryFlags=0 WHERE ID=1",
        "UPDATE ColumnStorage SET Statistics_MinDataID=4 WHERE ID=1",
        "UPDATE SegmentMapStorage SET Type=2",
    ],
)
def test_unverified_catalogue_shape_keeps_counts_and_omits_values(tmp_path, change):
    doc = doctwill.load(stored_report(tmp_path, change=change))
    assert doc.metadata["powerbi_model"]["tables"][0]["row_count"] == 3
    assert not doc.tables or doc.tables[0]["headers"] == ["Amount"]
    assert "台北" not in doc.content
    assert any("Orders[Item]" in w for w in doc.warnings)


def test_segment_map_type_must_match_the_segment_count(tmp_path):
    path = stored_report(tmp_path, count=16386, change="UPDATE SegmentMapStorage SET Type=3")
    doc = doctwill.load(path, max_cells=8)
    assert not doc.tables
    assert doc.metadata["powerbi_model"]["tables"][0]["row_count"] == 16386
    assert any("Orders[Item]" in w for w in doc.warnings)


@pytest.mark.parametrize("suffix", ["Dataset", "SemanticModel"])
@pytest.mark.parametrize("zipped", [False, True])
def test_model_suffix_alone_does_not_consume_regular_documents(tmp_path, suffix, zipped):
    name = f"Survey.{suffix}"
    parts = {f"{name}/answers.csv": "a,b\n1,2\n", f"{name}/notes.md": "# Notes"}
    if zipped:
        source = tmp_path / "survey.zip"
        with zipfile.ZipFile(source, "w") as z:
            for path, text in parts.items():
                z.writestr(path, text)
    else:
        source = tmp_path
        (source / name).mkdir()
        for path, text in parts.items():
            (source / path).write_text(text)
    docs = list(doctwill.ingest(source))
    assert {d.path for d in docs} == set(parts)
    assert all(d.status == "ok" for d in docs)


@pytest.mark.parametrize("padded", [False, True])
def test_only_xpress_backups_and_empty_members(tmp_path, padded):
    import sqlite3

    path = tmp_path / "sample.db"
    with sqlite3.connect(path) as db:
        db.executescript("""
            CREATE TABLE [Table](ID INTEGER PRIMARY KEY, Name TEXT, IsHidden INTEGER);
            INSERT INTO [Table] VALUES(1,'Orders',0);
            CREATE TABLE [Column](ID INTEGER PRIMARY KEY, TableID INTEGER, IsHidden INTEGER);
        """)
    clear = model_package(path.read_bytes(), padding=padded)
    doc = doctwill.load_bytes("orders.pbix", saved_model(fixed_xpress(clear) if padded else clear))
    if padded:
        assert doc.metadata["powerbi_model"]["tables"][0]["name"] == "Orders"
    else:
        assert "powerbi_model" not in doc.metadata and "Purchases" in doc.content
        assert any("encoding" in w for w in doc.warnings)


def test_database_identifiers_error_codes_and_redacted_literals():
    partitions = [
        "Sql.Database(Server, Database, [Query=\"SELECT x FROM Results WHERE Reason = 'InvalidSourceCredentialSetting'\"])",
        'Web.Contents("https://example.invalid/status", [Headers=[ApiKey="Private""Value"]])',
        'Web.Contents("https://example.invalid/rates?token=PrivateUrl")',
        'let Password = "PrivateFirst" & "PrivateSecond" in Password',
    ]
    model = {
        "expressions": [
            {
                "kind": "m",
                "name": "ServiceDatabase",
                "expression": '"warehouse2026-regional-north" meta [IsParameterQuery=true]',
            },
            {
                "kind": "m",
                "name": "Password",
                "expression": '"Private-1234-test" meta [IsParameterQuery=true]',
            },
        ],
        "tables": [
            {
                "name": "Results",
                "partitions": [{"source": {"type": "m", "expression": s}} for s in partitions],
            }
        ],
    }
    doc = doctwill.load_bytes("sample.bim", json.dumps({"model": model}).encode())
    assert "warehouse2026-regional-north" in doc.content
    assert "InvalidSourceCredentialSetting" in doc.content
    assert 'Web.Contents("https://example.invalid/status"' in doc.content
    assert 'Web.Contents("[withheld]")' in doc.content
    assert 'ApiKey="[withheld]"' in doc.content
    assert "Private" not in str(doc.to_dict())
    assert any("credentials" in w for w in doc.warnings)


@pytest.mark.parametrize(
    "extra",
    [
        ', #"X-Custom"="PrivateHeader"',
        ', RelativePath="path/PrivatePath"',
        ', Query=[account="PrivateAccount"]',
        ', Tag="PrivateStep"',
        " // PrivateComment\n",
        " /* PrivateNote */",
    ],
)
def test_masked_secret_does_not_expose_neighboring_literals_or_comments(extra):
    base = 'Web.Contents("https://example.invalid/status", [Authorization="Bearer PrivateKeyValue"'
    body = base + ("])" + extra if extra.startswith(" ") else extra + "])")
    source = {"type": "m", "expression": body}
    data = {"model": {"tables": [{"name": "T", "partitions": [{"source": source}]}]}}
    doc = doctwill.load_bytes("test.bim", json.dumps(data).encode())
    assert "Private" not in str(doc.to_dict())
    assert "Web.Contents" not in doc.content
    assert any("credentials" in w for w in doc.warnings)


def test_a_wrong_table_name_gets_the_visible_names(tmp_path):
    path = stored_report(
        tmp_path,
        change="""
        INSERT INTO [Table] VALUES(2,'Withheld table',1), (3,'Order lines of the year',0), (4,'Cities',0);
        INSERT INTO [Column](ID, TableID, ExplicitName, ExplicitDataType, IsHidden)
            VALUES(4,2,'Withheld',2,0), (5,3,'Line',2,0), (6,4,'City',2,0);
        """,
    )
    loader = doctwill.Loader()
    with pytest.raises(doctwill.DocumentError) as wrong:
        loader.rows(path, table="order")
    # The names that resemble the wanted one come first, and nothing hidden is told.
    assert str(wrong.value) == (
        "No visible table is named 'order'. Visible tables: Orders, Order lines of the year, Cities."
    )
    with pytest.raises(doctwill.DocumentError) as hidden:
        loader.rows(path, table="Withheld table")
    assert str(hidden.value).startswith("No visible table is named 'Withheld table'. Visible tables: Orders,")
    assert str(hidden.value).count("Withheld") == 1
    with pytest.raises(doctwill.DocumentError) as several:
        loader.rows(path)
    assert str(several.value) == (
        "Choose one of the visible tables by name. Visible tables: Orders, Order lines of the year, Cities."
    )


def test_the_list_of_visible_tables_is_bounded(tmp_path):
    rows = ", ".join(f"({i},'Table {i} {'long ' * 60}',0)" for i in range(2, 60))
    columns = ", ".join(f"({i + 10},{i},'Value',2,0)" for i in range(2, 60))
    path = stored_report(
        tmp_path,
        change=f"""
        INSERT INTO [Table] VALUES{rows};
        INSERT INTO [Column](ID, TableID, ExplicitName, ExplicitDataType, IsHidden) VALUES{columns};
        """,
    )
    with pytest.raises(doctwill.DocumentError) as wrong:
        doctwill.Loader().rows(path, table="Fact " * 400)
    message = str(wrong.value)
    assert message.endswith(" and 39 more.") and len(message) < 2000


def unread_layout():
    def literal(text):
        return {"expr": {"Literal": {"Value": f"'{text}'"}}}

    measure = {
        "expr": {
            "Measure": {"Expression": {"SourceRef": {"Entity": "Withheld"}}, "Property": "Withheld title"}
        }
    }

    def visual(kind, fields=(), title=None, text=None, **more):
        single = {"visualType": kind, "projections": {"Values": list(fields)}, **more}
        if title is not None:
            single["vcObjects"] = {"title": [{"properties": {"text": title}}]}
        if text is not None:
            single["objects"] = {"general": [{"properties": {"paragraphs": [{"textRuns": text}]}}]}
        return {"config": json.dumps({"name": f"{kind}{len(fields)}", "singleVisual": single})}

    level = {"field": {"HierarchyLevel": {"Level": "Withheld level"}}}
    return {
        "sections": [
            {
                "displayName": "Sales\n overview",
                "visualContainers": [
                    visual("card", [{"queryRef": "Fact.Actual"}], measure),
                    visual("tableEx", [{"queryRef": "Fact.Plan"}, level], literal("By region")),
                    visual("textbox", text=[{"value": "Seen "}, {"value": {"expr": {}}}]),
                    visual("card", [level], measure, display={"mode": "hidden"}),
                    {"config": "{"},
                    {"config": "{"},
                ],
            },
            {
                "displayName": "Withheld page",
                "ordinal": 1,
                "config": '{"visibility":1}',
                "visualContainers": [visual("card", [level], measure), {"config": "{"}],
            },
            {"displayName": "Withheld name", "ordinal": 2, "config": "{"},
            {
                "ordinal": 3,
                "visualContainers": [visual("card", [{"queryRef": f"Fact.C{i}"}], measure) for i in range(6)],
            },
        ]
    }


def unread_package():
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        z.writestr("Version", "1.28".encode("utf-16le"))
        z.writestr("Report/Layout", json.dumps(unread_layout()).encode("utf-16le"))
    return data.getvalue()


def test_a_partial_report_says_what_it_could_not_read():
    doc = doctwill.load_bytes("report.pbix", unread_package())
    assert doc.metadata["incomplete"] is True
    assert doc.warnings == [
        # A page or visual without readable settings may be a hidden one: it is counted, not named.
        (
            "Power BI pages or visuals with unreadable settings were omitted: "
            '2 visuals on page "Sales overview"; page 3.'
        ),
        (
            "Some Power BI fields or dynamic text could not be read: "
            'the title of the visual Card (Fact.Actual) on page "Sales overview"; '
            'a field under Values of the visual Table — By region on page "Sales overview"; '
            'a part of the text of the visual Text box on page "Sales overview"; '
            "the title of the visual Card (Fact.C0) on page 4; "
            "the title of the visual Card (Fact.C1) on page 4; and 4 more."
        ),
    ]
    assert "Withheld" not in str(doc.to_dict())
    (item,) = doctwill.ingest(unread_package())
    assert item.status == "partial" and item.warnings[-2:] == doc.warnings


def test_a_partial_model_says_which_definitions_are_missing():
    model = {
        "compatibilityLevel": 1567,
        "model": {
            "tables": [
                {
                    "name": "Sales",
                    "columns": [{"name": "Net"}, {"dataType": "int64"}, {"isHidden": True}],
                    "measures": [
                        {"name": "Total"},
                        {"name": "Share", "expression": {"bad": 1}},
                        {"name": "Withheld", "isHidden": True},
                        {"name": "Margin", "expression": "1"},
                    ],
                    "partitions": [{"source": {"type": "entity"}}],
                },
                {"name": "Withheld table", "isHidden": True, "columns": [{}], "partitions": [{"source": {}}]},
            ]
        },
    }
    doc = doctwill.load_bytes("sales.bim", json.dumps(model).encode())
    assert doc.warnings == [
        (
            "Power BI model definitions were incomplete or unsupported: "
            "a column of Sales; Measure Sales[Share]; the source of Sales."
        ),
        "Power BI measures have no saved formula: Sales[Total].",
    ]
    assert "Withheld" not in str(doc.to_dict())


def scripted_measure(program, other=""):
    page = "<article>" + "Inventory and shipping. " * 160
    html = f"{page}<script>{program}</script><footer>Capacity</footer></article>"
    expression = '"' + html.replace('"', '""') + '"' + other
    table = {"name": "Chart", "measures": [{"name": "Overview", "expression": expression}]}
    return json.dumps({"model": {"tables": [table]}}).encode()


@pytest.mark.parametrize(
    "program",
    [
        "var pw=480; draw(pw);",
        "var pw=320, ph=180; draw(pw, ph);",
        "let pw = window.innerWidth; draw(pw);",
        "const pw = document.documentElement.clientWidth; draw(pw);",
    ],
)
def test_measures_keep_scripts_with_plain_width_declarations(program, tmp_path):
    path = tmp_path / "screen.bim"
    path.write_bytes(scripted_measure(program))
    doc = doctwill.load(path)
    assert program in doc.content and "<footer>Capacity" in doc.content
    assert not any("credentials" in message for message in doc.warnings)
    (result,) = doctwill.ingest(path)
    text = " ".join(packet["text"] for packet in result.chunks)
    assert program in text and "Inventory and shipping" in text


@pytest.mark.parametrize("value", ["'u7Jf4g'", '"u7Jf4g"', "7159", "'451'"])
def test_measures_with_a_possible_password_keep_the_rest_of_the_literal(value):
    doc = doctwill.load_bytes("screen.bim", scripted_measure(f"let pw={value}; draw();"))
    assert "Inventory and shipping" in doc.content and "draw();" in doc.content
    assert value.strip("'\x22") not in str(doc.to_dict())
    assert "[withheld]" in doc.content and any("credentials" in warning for warning in doc.warnings)


@pytest.mark.parametrize(
    "program",
    [
        "let pw='u7Jf' + '4g';",
        "let pw=480; alert('pw=u7Jf4g');",
        "let pw=480; var x = 'PIN: 7159';",
        "var binding = {pw: 'u7Jf4g'};",
    ],
)
def test_unknown_script_values_are_still_withheld(program):
    doc = doctwill.load_bytes("screen.bim", scripted_measure(program))
    assert "u7Jf" not in str(doc.to_dict()) and "7159" not in str(doc.to_dict())
    assert any("credentials" in warning for warning in doc.warnings)


def test_dimensions_do_not_exempt_another_credential_in_the_measure():
    program = "var pw=480; draw(pw);"
    data = scripted_measure(program, ' & IF([pw]="u7Jf4g","x","y")')
    doc = doctwill.load_bytes("screen.bim", data)
    assert "u7Jf4g" not in str(doc.to_dict())
    assert any("credentials" in message for message in doc.warnings)
