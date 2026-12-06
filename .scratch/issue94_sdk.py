def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:70])
        s = s.replace(old, new, 1)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

edit('sdk/js/test/sql.test.ts', [
("""			const streamed = await caught(app.tx(async tx => tx.with(packages).upload('big.js')))
			expect(streamed).toBeInstanceOf(InvalidError)
		})
""",
"""			const streamed = await caught(app.tx(async tx => tx.with(packages).upload('big.js')))
			expect(streamed).toBeInstanceOf(InvalidError)
		})

		// contract: BLOB-25
		test('a folder is listed and cleared inside a transaction, as the transaction left it', async () => {
			const packs = app.files('packs')
			const svg = new TextEncoder().encode('<svg/>')
			const paths = (page: { files: { path: string }[] }) => page.files.map(file => file.path)
			await app.tx(async tx => {
				const brands = tx.with(packs.folder('brands'))
				await brands.put('icons/youtube.svg', svg)
				await brands.put('icons/vimeo.svg', svg)
				expect(paths(await brands.list())).toEqual(['icons/vimeo.svg', 'icons/youtube.svg'])
			})
			await app.tx(async tx => {
				const brands = tx.with(packs.folder('brands'))
				await brands.clear()
				expect(paths(await brands.list())).toEqual([])
				await brands.put('icons/youtube.svg', svg)
			})
			expect(paths(await packs.list())).toEqual(['brands/icons/youtube.svg'])
			const declined = await caught(
				app.tx(async tx => {
					await tx.with(packs).clear()
					throw new Error('declined')
				}),
			)
			expect((declined as Error).message).toBe('declined')
			expect(paths(await packs.list())).toEqual(['brands/icons/youtube.svg'])
		})
"""),
])

edit('sdk/python/tests/test_sql.py', [
("""async def test_a_transaction_refuses_a_handle_kept_elsewhere_or_one_made_after_it_began(""",
"""# contract: BLOB-25
async def test_a_folder_is_listed_and_cleared_inside_a_transaction_as_the_transaction_left_it(
    app: tinystore.Database,
) -> None:
    packs = app.files("packs")

    def paths(page: tinystore.FilePage) -> list[str]:
        return [file.path for file in page.files]

    async def first(tx: tinystore.SqlTx) -> None:
        brands = tx.with_(packs.folder("brands"))
        await brands.put("icons/youtube.svg", b"<svg/>")
        await brands.put("icons/vimeo.svg", b"<svg/>")
        assert paths(await brands.list()) == ["icons/vimeo.svg", "icons/youtube.svg"]

    await app.tx(first)

    async def second(tx: tinystore.SqlTx) -> None:
        brands = tx.with_(packs.folder("brands"))
        await brands.clear()
        assert paths(await brands.list()) == []
        await brands.put("icons/youtube.svg", b"<svg/>")

    await app.tx(second)
    assert paths(await packs.list()) == ["brands/icons/youtube.svg"]

    async def declined(tx: tinystore.SqlTx) -> None:
        await tx.with_(packs).clear()
        raise RuntimeError("declined")

    with pytest.raises(RuntimeError, match="declined"):
        await app.tx(declined)
    assert paths(await packs.list()) == ["brands/icons/youtube.svg"]


async def test_a_transaction_refuses_a_handle_kept_elsewhere_or_one_made_after_it_began("""),
])

edit('sdk/go/blobs/database_test.go', [
("""		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("an upload inside a transaction: %v", err)
		}
	})
}
""",
"""		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("an upload inside a transaction: %v", err)
		}
	})
}

// contract: BLOB-25
func TestAFolderIsListedAndClearedInsideATransactionAsTheTransactionLeftIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "app", sqldb.Migrations(fstest.MapFS{
			"0001_plugins.sql": {Data: []byte("create table plugins (file text primary key) strict")},
		})))
		packs := ways.Must(blobs.OpenFiles(app, "packs"))
		paths := func(files *blobs.Files) []string {
			found := []string{}
			for _, file := range ways.Must(files.List(ctx)).Files {
				found = append(found, file.Path)
			}
			return found
		}
		svg := func() *bytes.Reader { return bytes.NewReader([]byte("<svg/>")) }
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			brands := packs.Folder("brands").In(tx)
			if _, err := brands.Put(ctx, "icons/youtube.svg", svg()); err != nil {
				return err
			}
			_, err := brands.Put(ctx, "icons/vimeo.svg", svg())
			return err
		}))
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			brands := packs.Folder("brands").In(tx)
			if err := brands.Clear(ctx); err != nil {
				return err
			}
			if left := paths(brands); len(left) != 0 {
				t.Fatalf("a list inside sees the clear: %v", left)
			}
			_, err := brands.Put(ctx, "icons/youtube.svg", svg())
			return err
		}))
		if left := paths(packs); !slices.Equal(left, []string{"brands/icons/youtube.svg"}) {
			t.Fatalf("the folder replaced whole: %v", left)
		}
		declined := errors.New("declined")
		err := app.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := packs.In(tx).Clear(ctx); err != nil {
				return err
			}
			return declined
		})
		if !errors.Is(err, declined) {
			t.Fatalf("tx %v", err)
		}
		if left := paths(packs); !slices.Equal(left, []string{"brands/icons/youtube.svg"}) {
			t.Fatalf("a clear rolls back: %v", left)
		}
	})
}
"""),
])

edit('sdk/go/blobs/files.go', [
("""// In is the files inside a database's transaction: their writes, Put,
// Create, Delete, Copy and Rename, commit with its rows, and Head sees what
// it wrote. Files kept elsewhere are refused at their first call.""",
"""// In is the files inside a database's transaction: their writes, Put,
// Create, Delete, Copy, Rename and Clear, commit with its rows, and Head
// and List see what it wrote. Files kept elsewhere are refused at their
// first call."""),
])
print('ok')
