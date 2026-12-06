import re, sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read()
old_read = text[text.index("    async def read(self, **query: Unpack[SeriesQuery]) -> list[Series]:"):text.index("    async def latest(self, **query")]
new_read = '''    async def read(self, **query: Unpack[SeriesQuery]) -> SeriesPage:
        """The samples of each series the query finds, in its range: whole, or a LimitError naming its bound.

        With limit, a page, which may hold fewer samples than limit and still have next.
        """
        parts = [MetricsRead.decode(part) for part in await self._download("metrics.read", MetricsQuery.encode(_query_of(query)))]
        series: list[Series] = []
        more = False
        for piece in (each for part in parts for each in part.get("series", [])):
            times, values = _times_of(piece.get("times", b"")), _values_of(piece.get("values", b""))
            if more and series:
                cast("array[int]", series[-1].times).extend(times)
                cast("array[float]", series[-1].values).extend(values)
            else:
                kind = piece.get("kind", "gauge")
                series.append(Series(piece.get("name", ""), kind, dict(piece.get("labels", {})), None, times, values))
            more = piece.get("more", False)
            series[-1].more = more

        async def read_on(after: str) -> SeriesPage:
            return await self.read(**{**query, "after": after})

        return SeriesPage(series, parts[-1].get("next") if parts else None, read_on)

'''
text = text.replace(old_read, new_read)
old_agg = text[text.index("    async def aggregate(self, **query: Unpack[AggregateQuery]) -> list[Aggregate]:"):text.index("    async def explain(self, **query")]
new_agg = '''    async def aggregate(self, **query: Unpack[AggregateQuery]) -> AggregatePage:
        """The buckets of each group of the series the query finds, each one exact value of op, rounded once.

        With limit, a page, which ends between two whole buckets of a group.
        """
        if "op" not in query:
            raise InvalidError(
                "an aggregate takes an op: count, sum, avg, min, max, increase, rate, delta, first, last, p95"
            )
        asked = MetricsAggregateAsked.encode(_aggregate_of(query))
        parts = [MetricsAggregates.decode(part) for part in await self._download("metrics.aggregate", asked)]
        groups: list[Aggregate] = []
        more = False
        for piece in (each for part in parts for each in part.get("groups", [])):
            buckets = [_bucket_of(bucket) for bucket in piece.get("buckets", [])]
            if more and groups:
                buckets = groups.pop().buckets + buckets
                piece = {**piece, "name": piece.get("name", ""), "labels": piece.get("labels", {})}
            more = piece.get("more", False)
            groups.append(Aggregate(piece.get("name", ""), dict(piece.get("labels", {})), buckets, more))

        async def read_on(after: str) -> AggregatePage:
            return await self.aggregate(**{**query, "after": after})

        return AggregatePage(groups, parts[-1].get("next") if parts else None, read_on)

'''
text = text.replace(old_agg, new_agg)
open(path, "w", encoding="utf-8", newline="\n").write(text)
