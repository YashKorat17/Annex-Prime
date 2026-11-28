package app

import (
	"bufio"
	"fmt"
	"log"
	"net"
	"net/url"
	"os"
	"regexp"
	"strconv"
	"strings"
)

type Config struct {
	Addr, MongoURI, Database, StatsDatabase, RedisAddr, RedisPassword, QdrantURL, QdrantKey string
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
	// AnnexOne Cloud (cloud.go): CloudURL (CLOUD_URL) is the runner on the private network and CloudKey (CLOUD_KEY) the key
	// both share; blank turns hosting off. Sites open at <slug>.<CloudDomain> (CLOUD_DOMAIN, else DOMAIN). The rest are a
	// new site's limits: disk, memory, CPU in thousandths of a core, bandwidth a month, upload size, build minutes and a
	// visitor's requests a minute.
	CloudURL, CloudKey, CloudDomain                                         string
	CloudDiskMB, CloudMemoryMB, CloudCPUMilli, CloudBandwidthGB, CloudUploadMB int
	CloudBuildMinutes, CloudRPM                                             int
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
	c := Config{Addr: env("API_ADDR", "127.0.0.1:8080"), MongoURI: env("MONGODB_URI", "mongodb://127.0.0.1:27018/?replicaSet=rs0&directConnection=true"), Database: env("MONGODB_DATABASE", "annexprime"), StatsDatabase: env("STATISTICS_DATABASE", "statistics"), RedisAddr: env("REDIS_ADDR", "127.0.0.1:6379"), RedisPassword: os.Getenv("REDIS_PASSWORD"), QdrantURL: strings.TrimRight(env("QDRANT_URL", "http://127.0.0.1:6333"), "/"), QdrantKey: os.Getenv("QDRANT_API_KEY"), SecureCookies: os.Getenv("COOKIE_SECURE") == "true",
		SMTPHost: os.Getenv("SMTP_HOST"), SMTPPort: env("SMTP_PORT", "587"), SMTPUser: os.Getenv("SMTP_USER"), SMTPPassword: env("SMTP_PASSWORD", os.Getenv("SMTP_PASS")), SMTPFrom: env("SMTP_FROM", os.Getenv("SMTP_USER")),
		UploadDir: env("UPLOAD_DIR", "../uploads"), DownloadDir: env("DOWNLOAD_DIR", "../downloads"), QdrantCollection: env("QDRANT_COLLECTION", "annexprime_records"), BackupDir: env("BACKUP_DIR", "data/backups"), LogDir: env("LOG_DIR", "data/logs"), StaticDir: os.Getenv("STATIC_DIR"), TLSCert: os.Getenv("TLS_CERT"), TLSKey: os.Getenv("TLS_KEY"), TrustedProxies: cleanList(strings.Split(os.Getenv("TRUSTED_PROXIES"), ",")), CareEmail: strings.TrimSpace(os.Getenv("CARE_EMAIL")), RootEmail: strings.ToLower(strings.TrimSpace(env("ROOT_EMAIL", "yashkorat17@gmail.com"))), Domain: strings.ToLower(strings.Trim(strings.TrimSpace(os.Getenv("DOMAIN")), ".")), PinSecret: os.Getenv("MPIN_KEY")}
	c.Version = readVersion()
	c.CloudURL, c.CloudKey = strings.TrimRight(strings.TrimSpace(os.Getenv("CLOUD_URL")), "/"), os.Getenv("CLOUD_KEY")
	c.CloudDomain = strings.ToLower(strings.Trim(strings.TrimSpace(os.Getenv("CLOUD_DOMAIN")), "."))
	for _, n := range []struct {
		to       *int
		key      string
		fallback int
	}{{&c.CloudDiskMB, "CLOUD_DISK_MB", 1024}, {&c.CloudMemoryMB, "CLOUD_MEMORY_MB", 512}, {&c.CloudCPUMilli, "CLOUD_CPU_MILLI", 500}, {&c.CloudBandwidthGB, "CLOUD_BANDWIDTH_GB", 50}, {&c.CloudUploadMB, "CLOUD_UPLOAD_MB", 200}, {&c.CloudBuildMinutes, "CLOUD_BUILD_MINUTES", 15}, {&c.CloudRPM, "CLOUD_RPM", 600}} {
		if v, err := strconv.Atoi(os.Getenv(n.key)); err == nil && v > 0 {
			*n.to = v
		} else {
			*n.to = n.fallback
		}
	}
	// Without a long key the runner refuses every call, so hosting stays off rather than the API refusing to start.
	if c.CloudURL != "" && len(c.CloudKey) < 24 {
		log.Printf("AnnexOne Cloud is off: CLOUD_URL is set but CLOUD_KEY is blank or shorter than 24 characters")
		c.CloudURL = ""
	}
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
		c.Database, c.StatsDatabase, c.QdrantCollection, c.BackupDir = env("DEV_MONGODB_DATABASE", "annexprime_dev"), env("DEV_STATISTICS_DATABASE", "statistics_dev"), env("DEV_QDRANT_COLLECTION", "annexprime_dev_records"), env("DEV_BACKUP_DIR", "data/backups-dev")
		c.LogDir = env("DEV_LOG_DIR", "data/logs-dev")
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
	// MongoDB reachable only on this machine (a Windows service other apps share) may run without a password.
	if production && (!c.SecureCookies || (!strings.Contains(c.MongoURI, "@") && !loopbackURI(c.MongoURI)) || (c.Redis && c.RedisPassword == "")) {
		return c, fmt.Errorf("production requires HTTPS, secure cookies, authenticated MongoDB (or one on 127.0.0.1) and a Redis password")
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
