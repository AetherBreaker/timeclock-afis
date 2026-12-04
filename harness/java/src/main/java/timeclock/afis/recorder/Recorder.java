package timeclock.afis.recorder;

import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.time.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.function.*;
import java.util.stream.*;
import java.util.zip.*;
import com.google.gson.*;
import com.machinezoo.sourceafis.*;
import com.machinezoo.sourceafis.engine.configuration.Parameters;
import com.machinezoo.sourceafis.engine.extractor.OrientedSmoothing;
import com.machinezoo.sourceafis.engine.extractor.PixelwiseOrientations;
import com.machinezoo.sourceafis.engine.primitives.DoublePoint;
import com.machinezoo.sourceafis.engine.primitives.IntPoint;

/**
 * Records SourceAFIS 3.18.1's outputs for the Rust port's parity tests. Run it through harness/record.py, which mounts
 * the data folder at /data, the scans at /scans and tests/fixtures at /fixtures.
 */
public final class Recorder {
	/** The U.are.U 4500's resolution, which the clocks' scans have. */
	private static final double SCAN_DPI = 512;
	private static final long SEED = 20261204;
	private static final int TOP_PAIRS = 500;
	private static final int RANDOM_PAIRS = 500;
	private static final double PI2 = 2 * Math.PI;
	private static final Gson GSON = new GsonBuilder().disableHtmlEscaping().create();

	private record Scan(String id, int width, int height) {}

	private final Path data;
	private final Path scans;
	private final Path fixtures;

	private Recorder(Path data, Path scans, Path fixtures) {
		this.data = data;
		this.scans = scans;
		this.fixtures = fixtures;
	}

	public static void main(String[] argv) throws Exception {
		Path data = Path.of("/data");
		Path scans = null;
		Path fixtures = Path.of("/fixtures");
		String ids = "dev.txt";
		List<String> positional = new ArrayList<>();
		for (int i = 0; i < argv.length; ++i) {
			switch (argv[i]) {
				case "--data" -> data = Path.of(argv[++i]);
				case "--scans" -> scans = Path.of(argv[++i]);
				case "--fixtures" -> fixtures = Path.of(argv[++i]);
				case "--ids" -> ids = argv[++i];
				default -> positional.add(argv[i]);
			}
		}
		var recorder = new Recorder(data, scans != null ? scans : data.resolve("scans"), fixtures);
		long start = System.nanoTime();
		String mode = positional.isEmpty() ? "" : positional.get(0);
		switch (mode) {
			case "templates" -> recorder.templates();
			case "feeds" -> recorder.feeds(ids);
			case "scores" -> recorder.scores();
			case "match-feeds" -> recorder.matchFeeds();
			case "tables" -> recorder.tables();
			case "heap" -> recorder.heap();
			case "read-check" -> {
				if (positional.size() != 2)
					usage();
				if (!recorder.readCheck(Path.of(positional.get(1))))
					System.exit(1);
			}
			case "synthetic" -> recorder.synthetic();
			default -> usage();
		}
		System.out.printf("%s: done in %.1f s%n", mode, (System.nanoTime() - start) / 1e9);
	}

	private static void usage() {
		System.err.println("usage: Recorder (templates | feeds | scores | match-feeds | tables | heap | read-check <dir> | synthetic)"
			+ " [--data DIR] [--scans DIR] [--fixtures DIR] [--ids FILE]");
		System.exit(2);
	}

	// ---- Production-scan modes (write under the data folder) ----

	private void templates() throws IOException {
		Path out = fresh(data.resolve("java/templates"));
		List<Scan> all = index();
		parallel("template", all, scan -> Files.write(out.resolve(scan.id + ".cbor"), extract(scan).toByteArray()));
		System.out.println("templates: " + all.size() + " written");
	}

	private void feeds(String idsFile) throws IOException {
		Path out = fresh(data.resolve("java/feeds"));
		Map<String, Scan> byId = index().stream().collect(Collectors.toMap(Scan::id, scan -> scan));
		List<Scan> chosen = new ArrayList<>();
		for (String id : lines(data.resolve(idsFile))) {
			Scan scan = byId.get(id);
			if (scan == null)
				throw new IllegalArgumentException("scan " + id + " is not in index.tsv");
			chosen.add(scan);
		}
		parallel("feed", chosen, scan -> {
			var feed = new Feed(key -> true);
			try (feed) {
				extract(scan);
			}
			feed.write(out.resolve(scan.id + ".zip"));
		});
		System.out.println("feeds: " + chosen.size() + " written");
	}

	/** Every scan as probe against every pool scan, self pairs included, in index then pool order. */
	private void scores() throws IOException {
		List<Scan> all = index();
		List<String> pool = lines(data.resolve("pool.txt"));
		Map<String, FingerprintTemplate> templates = load(data.resolve("java/templates"), all.stream().map(Scan::id).toList());
		String[] rows = new String[all.size()];
		parallel("score", IntStream.range(0, all.size()).boxed().toList(), i -> {
			String probe = all.get(i).id;
			var matcher = new FingerprintMatcher(templates.get(probe));
			var text = new StringBuilder();
			for (String candidate : pool)
				text.append(probe).append('\t').append(candidate).append('\t').append(hex(matcher.match(templates.get(candidate)))).append('\n');
			rows[i] = text.toString();
		});
		try (var writer = Files.newBufferedWriter(data.resolve("java/scores.tsv"))) {
			for (String row : rows)
				writer.write(row);
		}
		System.out.println("scores: " + all.size() + " probes x " + pool.size() + " candidates");
	}

	/** The highest-scoring non-self pairs plus a seeded random draw from the other non-self pairs. */
	private void matchFeeds() throws IOException {
		record Pair(String probe, String candidate, long bits) {}
		List<Pair> ranked = new ArrayList<>();
		for (String line : lines(data.resolve("java/scores.tsv"))) {
			String[] fields = line.split("\t");
			if (!fields[0].equals(fields[1]))
				ranked.add(new Pair(fields[0], fields[1], Long.parseUnsignedLong(fields[2], 16)));
		}
		// List.sort is stable, so equal scores keep scores.tsv order.
		ranked.sort(Comparator.comparingDouble((Pair pair) -> Double.longBitsToDouble(pair.bits)).reversed());
		int top = Math.min(TOP_PAIRS, ranked.size());
		List<Pair> sample = new ArrayList<>(ranked.subList(0, top));
		List<Pair> rest = new ArrayList<>(ranked.subList(top, ranked.size()));
		var random = new Random(SEED);
		int draws = Math.min(RANDOM_PAIRS, rest.size());
		for (int i = 0; i < draws; ++i)
			Collections.swap(rest, i, i + random.nextInt(rest.size() - i));
		sample.addAll(rest.subList(0, draws));
		Files.write(data.resolve("java/match-sample.txt"), sample.stream().map(pair -> pair.probe + "\t" + pair.candidate).toList());

		Path out = fresh(data.resolve("java/match-feeds"));
		var ids = sample.stream().flatMap(pair -> Stream.of(pair.probe, pair.candidate)).distinct().toList();
		Map<String, FingerprintTemplate> templates = load(data.resolve("java/templates"), ids);
		parallel("match feed", sample, pair -> {
			// The probe's edge hash is logged while the matcher is built, so both happen inside the feed.
			var feed = new Feed(key -> true);
			double score;
			try (feed) {
				score = new FingerprintMatcher(templates.get(pair.probe)).match(templates.get(pair.candidate));
			}
			if (Double.doubleToRawLongBits(score) != pair.bits)
				throw new IllegalStateException("score " + hex(score) + " differs from scores.tsv " + hex(Double.longBitsToDouble(pair.bits)));
			feed.write(out.resolve(pair.probe + "__" + pair.candidate + ".zip"));
		});
		System.out.println("match-feeds: " + top + " top + " + draws + " random pairs");
	}

	/** Java, scoring templates another writer (the port) made for every scan, probes and pool alike, gives scores.tsv. */
	private boolean readCheck(Path dir) throws IOException {
		Map<String, Map<String, Long>> expected = new HashMap<>();
		for (String line : lines(data.resolve("java/scores.tsv"))) {
			String[] fields = line.split("\t");
			expected.computeIfAbsent(fields[0], probe -> new HashMap<>()).put(fields[1], Long.parseUnsignedLong(fields[2], 16));
		}
		List<String> pool = lines(data.resolve("pool.txt"));
		List<String> probes;
		try (var files = Files.list(dir)) {
			probes = files.map(path -> path.getFileName().toString()).filter(name -> name.endsWith(".cbor"))
				.map(name -> name.substring(0, name.length() - ".cbor".length())).sorted().toList();
		}
		Map<String, FingerprintTemplate> templates = load(dir, Stream.concat(probes.stream(), pool.stream()).distinct().toList());
		var differences = new ConcurrentLinkedQueue<String>();
		parallel("read-check", probes, probe -> {
			var matcher = new FingerprintMatcher(templates.get(probe));
			Map<String, Long> row = expected.getOrDefault(probe, Map.of());
			for (String candidate : pool) {
				double score = matcher.match(templates.get(candidate));
				Long want = row.get(candidate);
				if (want == null || want != Double.doubleToRawLongBits(score))
					differences.add(probe + "\t" + candidate + "\tgot " + hex(score) + "\twant " + (want == null ? "none" : hex(Double.longBitsToDouble(want))));
			}
		});
		System.out.println("read-check: " + probes.size() + " templates x " + pool.size() + " pool, " + differences.size() + " differences");
		differences.stream().sorted().limit(20).forEach(System.out::println);
		return differences.isEmpty();
	}

	// ---- Production-free fixtures (write under tests/fixtures) ----

	/**
	 * A synthetic image set described by synthetic/manifest.json (file, width, height, dpi, optional name): templates (or
	 * Java's exception), scores, minutiae.
	 */
	private void synthetic() throws IOException {
		Path dir = fixtures.resolve("synthetic");
		JsonArray images = JsonParser.parseString(Files.readString(dir.resolve("manifest.json"))).getAsJsonObject().getAsJsonArray("images");
		Path templateDir = fresh(dir.resolve("templates"));
		Path minutiaeDir = fresh(dir.resolve("minutiae"));
		Map<String, FingerprintTemplate> made = new LinkedHashMap<>();
		for (JsonElement element : images) {
			JsonObject image = element.getAsJsonObject();
			String file = image.get("file").getAsString();
			if (!file.endsWith(".raw.gz"))
				throw new IllegalArgumentException("synthetic images are .raw.gz: " + file);
			// An entry names its outputs when one file is extracted at several dpis.
			String stem = image.has("name") ? image.get("name").getAsString() : file.substring(0, file.length() - ".raw.gz".length());
			byte[] pixels;
			try (var in = new GZIPInputStream(Files.newInputStream(dir.resolve(file)))) {
				pixels = in.readAllBytes();
			}
			var feed = new Feed(key -> key.equals("version") || key.equals("skeleton-minutiae") || key.equals("top-minutiae"));
			FingerprintTemplate template;
			try (feed) {
				var options = new FingerprintImageOptions().dpi(image.get("dpi").getAsDouble());
				template = new FingerprintTemplate(new FingerprintImage(image.get("width").getAsInt(), image.get("height").getAsInt(), pixels, options));
			} catch (RuntimeException ex) {
				// The port must fail exactly where Java does; the class name is what the tests compare.
				Files.writeString(templateDir.resolve(stem + ".error"), ex.getClass().getName() + "\n");
				continue;
			}
			made.put(stem, template);
			Files.write(templateDir.resolve(stem + ".cbor"), template.toByteArray());
			feed.write(minutiaeDir.resolve(stem + ".zip"));
		}
		List<String> rows = new ArrayList<>();
		for (var probe : made.entrySet()) {
			var matcher = new FingerprintMatcher(probe.getValue());
			for (var candidate : made.entrySet())
				rows.add("{\"probe\": " + q(probe.getKey()) + ", \"candidate\": " + q(candidate.getKey()) + ", \"score\": "
					+ q(hex(matcher.match(candidate.getValue()))) + "}");
		}
		Files.writeString(dir.resolve("scores.json"), "{\n  \"scores\": " + block(rows, "    ") + "\n}\n");
		System.out.println("synthetic: " + made.size() + " templates, " + (images.size() - made.size()) + " errors");
	}

	/**
	 * The two image-independent tables (orientation sampling plan, smoothing lines) as SourceAFIS builds them, a log of
	 * every sin, cos and pow call that builds them, and an atan2 sweep. The log comes from our own rebuild of both
	 * tables, which must equal SourceAFIS's, so it records exactly the calls behind every table value.
	 */
	private void tables() throws Exception {
		Method planBuilder = PixelwiseOrientations.class.getDeclaredMethod("plan");
		planBuilder.setAccessible(true);
		Object[][] plan = (Object[][])planBuilder.invoke(null);
		Field offsetField = plan[0][0].getClass().getDeclaredField("offset");
		Field orientationField = plan[0][0].getClass().getDeclaredField("orientation");
		offsetField.setAccessible(true);
		orientationField.setAccessible(true);
		Method linesBuilder = OrientedSmoothing.class.getDeclaredMethod("lines", int.class, int.class, double.class);
		linesBuilder.setAccessible(true);
		var parallel = (IntPoint[][])linesBuilder.invoke(null, Parameters.PARALLEL_SMOOTHING_RESOLUTION, Parameters.PARALLEL_SMOOTHING_RADIUS, Parameters.PARALLEL_SMOOTHING_STEP);
		var orthogonal = (IntPoint[][])linesBuilder.invoke(null, Parameters.ORTHOGONAL_SMOOTHING_RESOLUTION, Parameters.ORTHOGONAL_SMOOTHING_RADIUS, Parameters.ORTHOGONAL_SMOOTHING_STEP);

		var log = new MathLog();
		List<String> splitRows = new ArrayList<>();
		long[][][] rebuilt = rebuildPlan(log);
		for (int split = 0; split < plan.length; ++split) {
			List<String> samples = new ArrayList<>();
			for (int j = 0; j < plan[split].length; ++j) {
				var offset = (IntPoint)offsetField.get(plan[split][j]);
				var orientation = (DoublePoint)orientationField.get(plan[split][j]);
				long[] mine = rebuilt[split][j];
				if (offset.x != mine[0] || offset.y != mine[1] || Double.doubleToRawLongBits(orientation.x) != mine[2] || Double.doubleToRawLongBits(orientation.y) != mine[3])
					throw new IllegalStateException("rebuilt sampling plan differs at split " + split + ", sample " + j);
				samples.add("{\"offset\": [" + offset.x + ", " + offset.y + "], \"orientation\": [" + q(hex(orientation.x)) + ", " + q(hex(orientation.y)) + "]}");
			}
			splitRows.add(block(samples, "      "));
		}
		String parallelJson = linesJson("parallel", parallel, rebuildLines(log, Parameters.PARALLEL_SMOOTHING_RESOLUTION, Parameters.PARALLEL_SMOOTHING_RADIUS, Parameters.PARALLEL_SMOOTHING_STEP));
		String orthogonalJson = linesJson("orthogonal", orthogonal, rebuildLines(log, Parameters.ORTHOGONAL_SMOOTHING_RESOLUTION, Parameters.ORTHOGONAL_SMOOTHING_RADIUS, Parameters.ORTHOGONAL_SMOOTHING_STEP));

		var random = new Random(SEED);
		List<String> atan2 = new ArrayList<>();
		for (int i = 0; i < 20_000; ++i) {
			// The first half are the integer vectors SourceAFIS feeds atan2 from pixel offsets; the rest are arbitrary doubles.
			double y = i < 10_000 ? random.nextInt(601) - 300 : random.nextGaussian();
			double x = i < 10_000 ? random.nextInt(601) - 300 : random.nextGaussian();
			atan2.add("[" + q(hex(y)) + ", " + q(hex(x)) + ", " + q(hex(Math.atan2(y, x))) + "]");
		}

		String json = "{\n"
			+ "  \"format\": \"Doubles are IEEE-754 bits in hex. sampling_plan: " + plan.length + " splits of {offset [x, y], orientation [x, y]}."
			+ " smoothing_lines: per angle bucket, the line's [x, y] points. calls: every Math sin/cos/pow behind those tables, in call order;"
			+ " role offset = drawing a sample offset, orientation = a sample's orientation vector, smoothing = a line direction."
			+ " atan2: [y, x, Math.atan2(y, x)].\",\n"
			+ "  \"sampling_plan\": " + block(splitRows, "    ") + ",\n"
			+ "  \"smoothing_lines\": {\n" + parallelJson + ",\n" + orthogonalJson + "\n  },\n"
			+ "  \"calls\": " + block(log.rows, "    ") + ",\n"
			+ "  \"atan2\": " + block(atan2, "    ") + "\n"
			+ "}\n";
		Files.writeString(fixtures.resolve("tables.json"), json);
		System.out.println("tables: " + log.rows.size() + " calls logged, rebuilt tables equal SourceAFIS's");
	}

	/** Every sample as {offset x, offset y, orientation x bits, orientation y bits}, drawn like SourceAFIS's plan. */
	private static long[][][] rebuildPlan(MathLog log) {
		final int prime = 1610612741;
		final long mask = (1 << 30) - 1;
		final double scaling = 1.0 / (1 << 30);
		// The int product overflows and wraps before it widens to the long state.
		long state = prime * prime * prime;
		long[][][] plan = new long[Parameters.ORIENTATION_SPLIT][Parameters.ORIENTATIONS_CHECKED][];
		for (long[][] split : plan) {
			for (int j = 0; j < split.length; ++j) {
				long x;
				long y;
				boolean rejected;
				do {
					state *= prime;
					double angle = ((state & mask) + 0.5) * scaling * Math.PI;
					state *= prime;
					double position = ((state & mask) + 0.5) * scaling;
					log.role = "offset";
					double distance = log.pow(Parameters.MAX_ORIENTATION_RADIUS / Parameters.MIN_ORIENTATION_RADIUS, position) * Parameters.MIN_ORIENTATION_RADIUS;
					double cos = log.cos(angle);
					double sin = log.sin(angle);
					x = Math.round(distance * cos);
					y = Math.round(distance * sin);
					rejected = (x == 0 && y == 0) || y < 0;
					for (int k = 0; k < j && !rejected; ++k)
						rejected = split[k][0] == x && split[k][1] == y;
				} while (rejected);
				double angle = Math.atan2(y, x);
				if (angle < 0)
					angle += PI2;
				double doubled = angle < Math.PI ? 2 * angle : 2 * (angle - Math.PI);
				double turned = doubled + Math.PI;
				if (turned >= PI2)
					turned -= PI2;
				log.role = "orientation";
				double cos = log.cos(turned);
				double sin = log.sin(turned);
				split[j] = new long[] { x, y, Double.doubleToRawLongBits(cos), Double.doubleToRawLongBits(sin) };
			}
		}
		return plan;
	}

	/** Per angle bucket: the origin, then each new rounded point along the direction with its mirror image. */
	private static List<List<int[]>> rebuildLines(MathLog log, int resolution, int radius, double step) {
		List<List<int[]>> lines = new ArrayList<>();
		log.role = "smoothing";
		for (int bucket = 0; bucket < resolution; ++bucket) {
			double angle = 0.5 * (PI2 * (2 * bucket + 1) / (2 * resolution));
			double dx = log.cos(angle);
			double dy = log.sin(angle);
			List<int[]> line = new ArrayList<>();
			line.add(new int[] { 0, 0 });
			for (double r = radius; r >= 0.5; r /= step) {
				int[] point = { (int)Math.round(r * dx), (int)Math.round(r * dy) };
				if (line.stream().noneMatch(seen -> Arrays.equals(seen, point))) {
					line.add(point);
					line.add(new int[] { -point[0], -point[1] });
				}
			}
			lines.add(line);
		}
		return lines;
	}

	private static String linesJson(String name, IntPoint[][] java, List<List<int[]>> mine) {
		if (mine.size() != java.length)
			throw new IllegalStateException("rebuilt " + name + " smoothing lines have " + mine.size() + " buckets");
		List<String> rows = new ArrayList<>();
		for (int bucket = 0; bucket < java.length; ++bucket) {
			List<String> points = new ArrayList<>();
			for (int i = 0; i < java[bucket].length; ++i) {
				IntPoint point = java[bucket][i];
				if (mine.get(bucket).size() != java[bucket].length || mine.get(bucket).get(i)[0] != point.x || mine.get(bucket).get(i)[1] != point.y)
					throw new IllegalStateException("rebuilt " + name + " smoothing line differs at bucket " + bucket);
				points.add("[" + point.x + ", " + point.y + "]");
			}
			rows.add("[" + String.join(", ", points) + "]");
		}
		return "    " + q(name) + ": " + block(rows, "      ");
	}

	/** Calls Math's sin, cos and pow and logs each call as a JSON row under the current role. */
	private static final class MathLog {
		final List<String> rows = new ArrayList<>();
		String role;

		double sin(double x) {
			return record("sin", Math.sin(x), x);
		}

		double cos(double x) {
			return record("cos", Math.cos(x), x);
		}

		double pow(double base, double exponent) {
			return record("pow", Math.pow(base, exponent), base, exponent);
		}

		private double record(String function, double result, double... args) {
			String argList = Arrays.stream(args).mapToObj(arg -> q(hex(arg))).collect(Collectors.joining(", "));
			rows.add("{\"role\": " + q(role) + ", \"fn\": " + q(function) + ", \"args\": [" + argList + "], \"result\": " + q(hex(result)) + "}");
			return result;
		}
	}

	/**
	 * Seeded push/pop sequences through java.util.PriorityQueue ordered on the key alone, as the matcher's queue is, so
	 * equal keys come out in the heap's own order. Most sequences draw from a few keys to force ties.
	 */
	private void heap() throws IOException {
		record Item(int id, int key) {}
		int[] keyRanges = { 1, 2, 3, 4, 8, 16, 1000 };
		var random = new Random(SEED);
		List<String> sequences = new ArrayList<>();
		for (int s = 0; s < 200; ++s) {
			int keyRange = keyRanges[s % keyRanges.length];
			int length = 1 + random.nextInt(400);
			double pushChance = 0.35 + 0.5 * random.nextDouble();
			var queue = new PriorityQueue<Item>(Comparator.comparingInt(Item::key));
			List<Integer> ops = new ArrayList<>();
			List<Integer> pops = new ArrayList<>();
			int pushed = 0;
			for (int step = 0; step < length; ++step) {
				if (queue.isEmpty() || random.nextDouble() < pushChance) {
					int key = random.nextInt(keyRange);
					queue.add(new Item(pushed++, key));
					ops.add(key);
				} else {
					pops.add(queue.poll().id);
					ops.add(-1);
				}
			}
			while (!queue.isEmpty()) {
				pops.add(queue.poll().id);
				ops.add(-1);
			}
			sequences.add("{\"ops\": " + ops + ", \"pops\": " + pops + "}");
		}
		String json = "{\n"
			+ "  \"format\": \"ops: a key >= 0 pushes an item with that key, whose id is the number of earlier pushes; -1 pops."
			+ " pops: the popped ids in order. Every sequence ends empty.\",\n"
			+ "  \"sequences\": " + block(sequences, "    ") + "\n"
			+ "}\n";
		Files.writeString(fixtures.resolve("heap.json"), json);
		System.out.println("heap: " + sequences.size() + " sequences");
	}

	// ---- Shared plumbing ----

	/**
	 * Keeps the feed entries its filter accepts, in the order SourceAFIS hands them out. One zip entry per key, named
	 * {@code NNNN-key.ext}: the sequence number keeps the matcher's repeated keys (a pairing and a score per root) apart
	 * and in order.
	 */
	private static final class Feed extends FingerprintTransparency {
		private final Predicate<String> filter;
		private final List<String> names = new ArrayList<>();
		private final List<byte[]> payloads = new ArrayList<>();

		Feed(Predicate<String> filter) {
			this.filter = filter;
		}

		@Override
		public boolean accepts(String key) {
			return filter.test(key);
		}

		@Override
		public void take(String key, String mime, byte[] data) {
			String suffix = switch (mime) {
				case "application/cbor" -> ".cbor";
				case "text/plain" -> ".txt";
				default -> ".dat";
			};
			names.add(String.format("%04d-%s%s", names.size(), key, suffix));
			payloads.add(data);
		}

		void write(Path path) throws IOException {
			try (var zip = new ZipOutputStream(new BufferedOutputStream(Files.newOutputStream(path)))) {
				for (int i = 0; i < names.size(); ++i) {
					var entry = new ZipEntry(names.get(i));
					// A fixed time keeps the committed synthetic zips byte-stable across recordings.
					entry.setTimeLocal(LocalDateTime.of(1980, 1, 1, 0, 0));
					zip.putNextEntry(entry);
					zip.write(payloads.get(i));
					zip.closeEntry();
				}
			}
		}
	}

	private FingerprintTemplate extract(Scan scan) throws IOException {
		byte[] pixels = Files.readAllBytes(scans.resolve(scan.id + ".raw"));
		return new FingerprintTemplate(new FingerprintImage(scan.width, scan.height, pixels, new FingerprintImageOptions().dpi(SCAN_DPI)));
	}

	/** index.tsv: one scan per line, {@code id \t width \t height}. */
	private List<Scan> index() throws IOException {
		return lines(scans.resolve("index.tsv")).stream().map(line -> line.split("\t"))
			.map(fields -> new Scan(fields[0], Integer.parseInt(fields[1]), Integer.parseInt(fields[2]))).toList();
	}

	private static List<String> lines(Path path) throws IOException {
		return Files.readAllLines(path).stream().filter(line -> !line.isEmpty()).toList();
	}

	private static Map<String, FingerprintTemplate> load(Path dir, List<String> ids) {
		Map<String, FingerprintTemplate> templates = new ConcurrentHashMap<>();
		parallel("template load", ids, id -> templates.put(id, new FingerprintTemplate(Files.readAllBytes(dir.resolve(id + ".cbor")))));
		return templates;
	}

	/** Creates the folder, or empties it of files left by an earlier recording. */
	private static Path fresh(Path dir) throws IOException {
		Files.createDirectories(dir);
		try (var files = Files.list(dir)) {
			for (Path file : files.filter(Files::isRegularFile).toList())
				Files.delete(file);
		}
		return dir;
	}

	private interface Task<T> {
		void run(T item) throws Exception;
	}

	/** Runs the task on every item across all cores, then fails if any item failed, listing each. */
	private static <T> void parallel(String what, List<T> items, Task<T> task) {
		var failures = new ConcurrentLinkedQueue<String>();
		items.parallelStream().forEach(item -> {
			try {
				task.run(item);
			} catch (Exception ex) {
				failures.add(item + ": " + ex);
			}
		});
		failures.forEach(failure -> System.err.println(what + " failed for " + failure));
		if (!failures.isEmpty())
			throw new IllegalStateException(failures.size() + " " + what + " failures");
	}

	private static String hex(double value) {
		String digits = Long.toHexString(Double.doubleToRawLongBits(value));
		return "0".repeat(16 - digits.length()) + digits;
	}

	private static String q(String text) {
		return GSON.toJson(text);
	}

	/** A JSON array with one element per line. */
	private static String block(List<String> elements, String indent) {
		if (elements.isEmpty())
			return "[]";
		return "[\n" + indent + String.join(",\n" + indent, elements) + "\n" + indent.substring(2) + "]";
	}
}
