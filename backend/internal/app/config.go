package app

import (
	"bufio"
	"fmt"
	"net"
	"net/url"
	"os"
	"regexp"
	"strconv"
	"strings"
)

type Config struct {
	Addr, MongoURI, Database, StatsDatabase, RedisAddr, RedisPassword, QdrantURL, QdrantKey string
	// ScyllaHosts, ScyllaPort, ScyllaUser, ScyllaPassword, ScyllaRF configure the ScyllaDB cluster.
	ScyllaHosts              []string
	ScyllaPort, ScyllaRF     int
	ScyllaUser, ScyllaPassword string
	// MartDatabase holds AnnexMart (MART_DATABASE) and FilesDatabase the uploads' records (FILES_DATABASE).
	MartDatabase, FilesDatabase string
	SMTPHost, SMTPPort, SMTPUser, SMTPPassword, SMTPFrom                     string
	// UploadDir holds every upload (images and files).
	UploadDir, BackupDir, QdrantCollection string
	// LogDir keeps a copy of every activity-log entry of every company, one JSON line each, a file per day
	// (usage.go). Deleting a company or restoring a backup never touches it.
	LogDir string
	// DownloadDir holds the installers the Downloads page offers (AnnexOne Desktop's .msi; scripts/Build-PrinterMsi.ps1).
	DownloadDir string
	// Production: the built frontend to serve, and the HTTPS certificate when the API terminates TLS itself.
	StaticDir, TLSCert, TLSKey string
	Origins, TrustedProxies    []string
	SecureCookies, Production  bool
	// Redis and Qdrant run only in production with USE_REDIS / USE_QDRANT=yes; otherwise the API keeps
	// sessions in its own memory and searches MongoDB.
	Redis, Qdrant bool
	// Kafka (USE_KAFKA=yes) carries the app's events (kafka.go) through Apache Kafka at KafkaBrokers,
	// signed in with KafkaUser and KafkaPassword; off, the API handles them itself.
	Kafka                    bool
	KafkaBrokers             []string
	KafkaUser, KafkaPassword string
	// CareEmail gets a copy of reports of fraud or misused data, since the business may be what they are about.
	CareEmail string
	// RootEmail (ROOT_EMAIL, yashkorat17@gmail.com unless set) picks the root account of the whole server: the first
	// company owner signed up with it becomes root for good (see claimRoot). Root alone uses backups, which hold the
	// whole database.
	RootEmail string
	// Domain (DOMAIN) is the site's domain; the app answers at it and the root console at master.<Domain>.
	Domain string
	// PinSecret (MPIN_KEY, 64 hex characters) is the server key M-Pins are hashed under, kept out of the database
	// (mpin.go); blank: the API keeps one in mpin.key next to the backups folder.
	PinSecret string
	// Version is the app's version (the VERSION file at the project's root, which the web app is built with too).
	Version string
}

var collectionName = regexp.MustCompile(`^[A-Za-z0-9._-]{1,64}$`)

func env(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

func envInt(key string, fallback int) int {
	if v := strings.TrimSpace(os.Getenv(key)); v != "" {
		if n, err := strconv.Atoi(v); err == nil && n > 0 {
			return n
		}
	}
	return fallback
}

// envYes reads a yes/no setting; anything but yes (or true) is no.
func envYes(key string) bool {
	v := strings.ToLower(strings.TrimSpace(os.Getenv(key)))
	return v == "yes" || v == "true"
}

// readVersion is the app's version from the VERSION file at the project's root (the API runs in backend/; the Docker
// image keeps it beside the API); "dev" without one.
func readVersion() string {
	for _, file := range []string{"../VERSION", "VERSION"} {
		if b, err := os.ReadFile(file); err == nil {
			if v := strings.TrimSpace(string(b)); v != "" {
				return v
			}
		}
	}
	return "dev"
}

func LoadConfig() (Config, error) {
	// The project's one .env (next to compose.yaml) holds every variable; backend/.env, from before,
	// only fills in what it lacks. Values set by the host or deployment always win.
	for _, file := range []string{"../.env", ".env"} {
		if err := loadEnvFile(file); err != nil {
			return Config{}, err
		}
	}
	c := Config{Addr: env("API_ADDR", "127.0.0.1:8080"), MongoURI: env("MONGODB_URI", "mongodb://127.0.0.1:27018/?replicaSet=rs0&directConnection=true"), Database: env("SCYLLA_KEYSPACE", env("MONGODB_DATABASE", "annexprime")), StatsDatabase: env("SCYLLA_STATS_KEYSPACE", env("STATISTICS_DATABASE", "statistics")), MartDatabase: env("SCYLLA_MART_KEYSPACE", env("MART_DATABASE", "annexmart")), FilesDatabase: env("SCYLLA_FILES_KEYSPACE", env("FILES_DATABASE", "annexfiles")),
		ScyllaHosts: cleanList(strings.Split(env("SCYLLA_HOSTS", "127.0.0.1"), ",")), ScyllaPort: envInt("SCYLLA_PORT", 9042), ScyllaUser: os.Getenv("SCYLLA_USER"), ScyllaPassword: os.Getenv("SCYLLA_PASSWORD"), ScyllaRF: envInt("SCYLLA_RF", 1),
		RedisAddr: env("REDIS_ADDR", "127.0.0.1:6379"), RedisPassword: os.Getenv("REDIS_PASSWORD"), QdrantURL: strings.TrimRight(env("QDRANT_URL", "http://127.0.0.1:6333"), "/"), QdrantKey: os.Getenv("QDRANT_API_KEY"), SecureCookies: os.Getenv("COOKIE_SECURE") == "true",
		SMTPHost: os.Getenv("SMTP_HOST"), SMTPPort: env("SMTP_PORT", "587"), SMTPUser: os.Getenv("SMTP_USER"), SMTPPassword: env("SMTP_PASSWORD", os.Getenv("SMTP_PASS")), SMTPFrom: env("SMTP_FROM", os.Getenv("SMTP_USER")),
		UploadDir: env("UPLOAD_DIR", "../uploads"), DownloadDir: env("DOWNLOAD_DIR", "../downloads"), QdrantCollection: env("QDRANT_COLLECTION", "annexprime_records"), BackupDir: env("BACKUP_DIR", "data/backups"), LogDir: env("LOG_DIR", "data/logs"), StaticDir: os.Getenv("STATIC_DIR"), TLSCert: os.Getenv("TLS_CERT"), TLSKey: os.Getenv("TLS_KEY"), TrustedProxies: cleanList(strings.Split(os.Getenv("TRUSTED_PROXIES"), ",")), CareEmail: strings.TrimSpace(os.Getenv("CARE_EMAIL")), RootEmail: strings.ToLower(strings.TrimSpace(env("ROOT_EMAIL", "yashkorat17@gmail.com"))), Domain: strings.ToLower(strings.Trim(strings.TrimSpace(os.Getenv("DOMAIN")), ".")), PinSecret: os.Getenv("MPIN_KEY")}
	c.Version = readVersion()
	// Gmail signs in with the whole address, not only the part before the @.
	if c.SMTPHost == "smtp.gmail.com" && c.SMTPUser != "" && !strings.Contains(c.SMTPUser, "@") {
		c.SMTPUser += "@gmail.com"
	}
	if (c.TLSCert == "") != (c.TLSKey == "") {
		return c, fmt.Errorf("set both TLS_CERT and TLS_KEY, or neither")
	}
	production := os.Getenv("APP_ENV") == "production"
	c.Production = production
	c.Redis = production && envYes("USE_REDIS")
	c.Qdrant = production && envYes("USE_QDRANT")
	// Unlike Redis and Qdrant, Kafka may run in development too, to try the events path; it is off unless asked for.
	c.Kafka = envYes("USE_KAFKA")
	c.KafkaBrokers = cleanList(strings.Split(env("KAFKA_BROKERS", "127.0.0.1:9092"), ","))
	c.KafkaUser, c.KafkaPassword = os.Getenv("KAFKA_USER"), os.Getenv("KAFKA_PASSWORD")
	// Development works on its own copy of the data (scripts/Start.ps1 copies MONGODB_DATABASE into it
	// once), with its own search collection and backups, so trying things never touches the business's records.
	if !production {
		c.Database, c.StatsDatabase, c.QdrantCollection, c.BackupDir = env("DEV_SCYLLA_KEYSPACE", env("DEV_MONGODB_DATABASE", "annexprime_dev")), env("DEV_SCYLLA_STATS_KEYSPACE", env("DEV_STATISTICS_DATABASE", "statistics_dev")), env("DEV_QDRANT_COLLECTION", "annexprime_dev_records"), env("DEV_BACKUP_DIR", "data/backups-dev")
		c.LogDir = env("DEV_LOG_DIR", "data/logs-dev")
		c.MartDatabase, c.FilesDatabase = env("DEV_SCYLLA_MART_KEYSPACE", env("DEV_MART_DATABASE", "annexmart_dev")), env("DEV_SCYLLA_FILES_KEYSPACE", env("DEV_FILES_DATABASE", "annexfiles_dev"))
	}
	// APP_ORIGIN is a comma-separated list. localhost also admits its loopback IP, which Vite prints.
	for _, origin := range strings.Split(env("APP_ORIGIN", "http://localhost:5173"), ",") {
		origin = strings.TrimSpace(origin)
		u, err := url.Parse(origin)
		if err != nil || u.Host == "" || (u.Scheme != "http" && u.Scheme != "https") || u.Path != "" {
			return c, fmt.Errorf("APP_ORIGIN must be a comma-separated list of origins without paths")
		}
		if production && u.Scheme != "https" {
			return c, fmt.Errorf("production requires HTTPS origins")
		}
		c.Origins = append(c.Origins, origin)
		if u.Hostname() == "localhost" {
			c.Origins = append(c.Origins, strings.Replace(origin, "//localhost", "//127.0.0.1", 1))
		}
	}
	if production && (!c.SecureCookies || len(c.ScyllaHosts) == 0 || (c.Redis && c.RedisPassword == "")) {
		return c, fmt.Errorf("production requires HTTPS, secure cookies, SCYLLA_HOSTS and a Redis password")
	}
	// The collection's name is part of every Qdrant address the API calls, so it must be a plain name.
	if c.Qdrant && (!collectionName.MatchString(c.QdrantCollection) || strings.Contains(c.QdrantCollection, "..")) {
		return c, fmt.Errorf("QDRANT_COLLECTION must be 1–64 letters, numbers, dots, hyphens or underscores")
	}
	// Qdrant holds every record's words, so one reachable from elsewhere must ask for a key.
	if c.Qdrant && c.QdrantKey == "" && !loopbackURI(c.QdrantURL) {
		return c, fmt.Errorf("production requires QDRANT_API_KEY for a Qdrant that is not on 127.0.0.1")
	}
	// Kafka holds the app's events (who saw which story, who signed out where), so it must ask for a password.
	if c.Kafka && (c.KafkaUser == "" || c.KafkaPassword == "" || len(c.KafkaBrokers) == 0) {
		return c, fmt.Errorf("USE_KAFKA needs KAFKA_BROKERS, KAFKA_USER and KAFKA_PASSWORD")
	}
	// Without SMTP, development prints sign-up and reset codes in the API terminal; production must email them.
	if production && (c.SMTPHost == "" || c.SMTPFrom == "") {
		return c, fmt.Errorf("production requires SMTP_HOST and SMTP_FROM to email verification codes")
	}
	if production && c.SMTPUser != "" && c.SMTPPassword == "" {
		return c, fmt.Errorf("production requires SMTP_PASSWORD with SMTP_USER; a blank one fails every email")
	}
	return c, nil
}

// loopbackURI reports whether every host of a MongoDB URI is this machine.
func loopbackURI(uri string) bool {
	u, err := url.Parse(uri)
	if err != nil || u.Host == "" {
		return false
	}
	for _, h := range strings.Split(u.Host, ",") {
		if host, _, e := net.SplitHostPort(h); e == nil {
			h = host
		}
		if ip := net.ParseIP(strings.Trim(h, "[]")); h != "localhost" && (ip == nil || !ip.IsLoopback()) {
			return false
		}
	}
	return true
}

// Local configuration never overrides values supplied by the deployment environment.
func loadEnvFile(path string) error {
	f, err := os.Open(path)
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("read environment file: %w", err)
	}
	defer f.Close()
	scanner := bufio.NewScanner(f)
	for line := 1; scanner.Scan(); line++ {
		value := strings.TrimSpace(strings.TrimPrefix(scanner.Text(), "\ufeff"))
		if value == "" || strings.HasPrefix(value, "#") {
			continue
		}
		key, val, ok := strings.Cut(value, "=")
		key = strings.TrimSpace(key)
		if !ok || key == "" || strings.ContainsAny(key, " \t\r\n") {
			return fmt.Errorf("invalid environment entry on line %d", line)
		}
		val = strings.TrimSpace(val)
		if len(val) >= 2 && ((val[0] == '"' && val[len(val)-1] == '"') || (val[0] == '\'' && val[len(val)-1] == '\'')) {
			val = val[1 : len(val)-1]
		}
		if _, present := os.LookupEnv(key); !present {
			if err := os.Setenv(key, val); err != nil {
				return fmt.Errorf("invalid environment key on line %d", line)
			}
		}
	}
	return scanner.Err()
}
