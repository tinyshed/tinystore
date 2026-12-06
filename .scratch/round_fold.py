def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:70])
        assert s.count(old) == 1 or True
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

M = 'crates/tinystore/src/metrics/'

edit(M + 'bucket.rs', [
("""    /// The sample before its first, which its first step begins at.
    before: Option<f64>,
""",
"""    /// The sample before its first, which its first step begins at.
    before: Option<f64>,
    /// Where the steps not yet in `exact` began: a counter's steps without a
    /// reset between them add up to its last sample less this one, exactly,
    /// so they are counted once, at a reset or when the bucket [`settles`].
    ///
    /// [`settles`]: Open::settled
    rising_from: Option<f64>,
"""),
("""            before: None,
            gap: false,
            partial: false,
        }
    }
""",
"""            before: None,
            rising_from: None,
            gap: false,
            partial: false,
        }
    }

    /// The bucket with every step counted, as a group joins it.
    pub(super) fn settled(mut self) -> Open {
        self.settle();
        self
    }

    /// Counts the steps since [`Open::rising_from`]: what the counter grew by
    /// from there to its last sample.
    fn settle(&mut self) {
        if let Some(from) = self.rising_from.take() {
            self.exact.add_float(self.last);
            self.exact.sub_float(from);
        }
    }
"""),
("""            Op::Increase | Op::Rate => {
                self.step(block.first);
                let increase = read(&sums.increase)?;""",
"""            Op::Increase | Op::Rate => {
                self.step(block.first);
                // the block's own steps come from its summary, so those before it end at its first sample
                self.last = block.first;
                self.settle();
                let increase = read(&sums.increase)?;"""),
("""        let Some(previous) = (if self.samples == 0 { self.before } else { Some(self.last) }) else { return };
        self.exact.add_float(value);
        if value < previous {
            self.resets += 1;
        } else {
            self.exact.sub_float(previous);
        }
    }
""",
"""        let Some(previous) = (if self.samples == 0 { self.before } else { Some(self.last) }) else { return };
        if value < previous {
            self.settle();
            self.exact.add_float(value);
            self.resets += 1;
        } else if self.rising_from.is_none() {
            self.rising_from = Some(previous);
        }
    }
"""),
("""        let mut open = Open::new(0, (0, 60_000));
        before.into_iter().for_each(|before| open.step_from(before));
        values.iter().for_each(|value| open.add(*value, op));
""",
"""        let mut open = Open::new(0, (0, 60_000));
        before.into_iter().for_each(|before| open.step_from(before));
        values.iter().for_each(|value| open.add(*value, op));
        let open = open.settled();
"""),
])

edit(M + 'counting.rs', [
("""                self.points.iter().try_for_each(|point| fold.sample(*point))?;
            }
            self.join(&mut fold, joining)?;
        }
        self.points.clear();
        series.decode_head(self.zstd, &mut self.points)?;
        self.points.iter().try_for_each(|point| fold.sample(*point))?;""",
"""                fold.samples(&self.points)?;
            }
            self.join(&mut fold, joining)?;
        }
        self.points.clear();
        series.decode_head(self.zstd, &mut self.points)?;
        fold.samples(&self.points)?;"""),
("""        let folded = member.points.iter().try_for_each(|point| fold.sample(*point));
        folded.map_err(|error| error.within(&member.found.kept))?;""",
"""        fold.samples(&member.points).map_err(|error| error.within(&member.found.kept))?;"""),
("""    fn sample(&mut self, point: Point) -> Result<()> {
        if point.at >= self.window.to {""",
"""    /// Counts samples in the order of their times. The one that opens a
    /// bucket is checked against the range and the bucket found for it; those
    /// after it up to the bucket's end need neither, which is nearly every
    /// sample of a chart: checking each against the range and finding its
    /// bucket again took more than counting it.
    fn samples(&mut self, points: &[Point]) -> Result<()> {
        let mut rest = points;
        while let Some((first, after)) = rest.split_first() {
            self.sample(*first)?;
            rest = &after[self.run(after)..];
        }
        Ok(())
    }

    /// Counts the samples at the start of `points` that lie in the open
    /// bucket and that every aggregate takes, and says how many they were:
    /// the first that ends the bucket, breaks the order of the times, or is
    /// no finite value a counter may have, is left to [`Fold::sample`].
    fn run(&mut self, points: &[Point]) -> usize {
        let (Some(open), Some(mut newest)) = (self.open.as_mut(), self.newest) else { return 0 };
        let (op, counts) = (self.op, self.kind != Kind::Gauge);
        let mut taken = 0;
        for point in points {
            let refused = !point.value.is_finite() || (counts && point.value < 0.0);
            if !open.ends_after(point.at) || point.at <= newest || refused {
                break;
            }
            open.add(point.value, op);
            newest = point.at;
            taken += 1;
        }
        if let Some(last) = points[..taken].last() {
            (self.newest, self.carried) = (Some(last.at), Some(*last));
        }
        taken
    }

    fn sample(&mut self, point: Point) -> Result<()> {
        if point.at >= self.window.to {"""),
("""    fn close(&mut self) {
        self.closed.extend(self.open.take());
    }""",
"""    fn close(&mut self) {
        self.closed.extend(self.open.take().map(Open::settled));
    }"""),
])
print('ok')
