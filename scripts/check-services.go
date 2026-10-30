// Run from backend: go run ../scripts/check-services.go
package main

import (
	"bufio"
	"context"
	"fmt"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/event"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"os"
	"strings"
	"time"
)

func main() {
	values := map[string]string{}
	if f, e := os.Open(".env"); e == nil {
		defer f.Close()
		s := bufio.NewScanner(f)
		for s.Scan() {
			k, v, ok := strings.Cut(strings.TrimPrefix(s.Text(), "\ufeff"), "=")
			if ok {
				values[k] = v
			}
		}
	}
	uri := values["MONGODB_URI"]
	if uri == "" {
		uri = "mongodb://127.0.0.1:27018/?replicaSet=rs0&directConnection=true"
	}
	addr := values["REDIS_ADDR"]
	if addr == "" {
		addr = "127.0.0.1:6379"
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	monitor := &event.ServerMonitor{ServerDescriptionChanged: func(e *event.ServerDescriptionChangedEvent) { fmt.Printf("MongoDB topology: %+v\n", e.NewDescription) }, ServerHeartbeatFailed: func(e *event.ServerHeartbeatFailedEvent) { fmt.Printf("MongoDB heartbeat: %v\n", e.Failure) }}
	m, e := mongo.Connect(options.Client().ApplyURI(uri).SetServerMonitor(monitor).SetConnectTimeout(10 * time.Second).SetServerSelectionTimeout(20 * time.Second))
	if e != nil {
		fmt.Println("MongoDB configuration failed:", e)
		os.Exit(1)
	}
	defer m.Disconnect(context.Background())
	if e = m.Ping(ctx, nil); e != nil {
		fmt.Println("MongoDB health check failed:", e)
		os.Exit(1)
	}
	fmt.Println("MongoDB: connected")
	r := redis.NewClient(&redis.Options{Addr: addr, Password: values["REDIS_PASSWORD"], DialTimeout: 5 * time.Second})
	defer r.Close()
	if e = r.Ping(ctx).Err(); e != nil {
		fmt.Println("Redis health check failed:", e)
		os.Exit(1)
	}
	fmt.Println("Redis: connected and authenticated")
}
