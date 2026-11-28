// Run from backend: go run ../scripts/check-services.go
package main

import (
	"annexprime/backend/internal/docdb"
	"bufio"
	"context"
	"fmt"
	"github.com/redis/go-redis/v9"
	"os"
	"strconv"
	"strings"
	"time"
)

func main() {
	values := map[string]string{}
	for _, p := range []string{"../.env", ".env"} {
		if f, e := os.Open(p); e == nil {
			s := bufio.NewScanner(f)
			for s.Scan() {
				k, v, ok := strings.Cut(strings.TrimPrefix(s.Text(), "\ufeff"), "=")
				if ok {
					if _, exists := values[k]; !exists {
						values[k] = v
					}
				}
			}
			_ = f.Close()
		}
	}
	hosts := values["SCYLLA_HOSTS"]
	if hosts == "" {
		hosts = "127.0.0.1"
	}
	port, _ := strconv.Atoi(values["SCYLLA_PORT"])
	if port <= 0 {
		port = 9042
	}
	addr := values["REDIS_ADDR"]
	if addr == "" {
		addr = "127.0.0.1:6379"
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	c, e := docdb.Connect(ctx, docdb.Config{
		Hosts:    strings.Split(hosts, ","),
		Port:     port,
		Username: values["SCYLLA_USER"],
		Password: values["SCYLLA_PASSWORD"],
	})
	if e != nil {
		fmt.Println("ScyllaDB connection failed:", e)
		os.Exit(1)
	}
	defer c.Disconnect(context.Background())
	if e = c.Ping(ctx); e != nil {
		fmt.Println("ScyllaDB health check failed:", e)
		os.Exit(1)
	}
	fmt.Println("ScyllaDB: connected")
	r := redis.NewClient(&redis.Options{Addr: addr, Password: values["REDIS_PASSWORD"], DialTimeout: 5 * time.Second})
	defer r.Close()
	if e = r.Ping(ctx).Err(); e != nil {
		fmt.Println("Redis health check failed:", e)
		os.Exit(1)
	}
	fmt.Println("Redis: connected and authenticated")
}
