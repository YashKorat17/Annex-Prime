package cloud

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
)

// docker talks to the Docker Engine API over its socket (DOCKER_HOST, unix:///var/run/docker.sock by default) with plain
// HTTP, so the runner needs no Docker SDK. Paths carry no API version: the engine answers them at its newest one.
type docker struct {
	http *http.Client
	base string
}

func newDocker(host string) (*docker, error) {
	u, err := url.Parse(host)
	if err != nil {
		return nil, fmt.Errorf("DOCKER_HOST %q: %w", host, err)
	}
	switch u.Scheme {
	case "unix":
		sock := u.Path
		tr := &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			var d net.Dialer
			return d.DialContext(ctx, "unix", sock)
		}}
		return &docker{http: &http.Client{Transport: tr}, base: "http://docker"}, nil
	case "tcp", "http":
		return &docker{http: &http.Client{}, base: "http://" + u.Host}, nil
	}
	return nil, fmt.Errorf("DOCKER_HOST %q: only unix:// and tcp:// are supported", host)
}

// call sends one request; a reply of 400 or more becomes an error with the engine's own message.
func (d *docker) call(ctx context.Context, method, path string, in, out any) error {
	var body io.Reader
	if in != nil {
		raw, err := json.Marshal(in)
		if err != nil {
			return err
		}
		body = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, method, d.base+path, body)
	if err != nil {
		return err
	}
	if in != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	res, err := d.http.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode >= 400 {
		var e struct{ Message string }
		raw, _ := io.ReadAll(io.LimitReader(res.Body, 64<<10))
		if json.Unmarshal(raw, &e) != nil || e.Message == "" {
			e.Message = strings.TrimSpace(string(raw))
		}
		return &engineError{status: res.StatusCode, msg: e.Message}
	}
	if out != nil {
		return json.NewDecoder(res.Body).Decode(out)
	}
	_, _ = io.Copy(io.Discard, res.Body)
	return nil
}

type engineError struct {
	status int
	msg    string
}

func (e *engineError) Error() string { return fmt.Sprintf("docker %d: %s", e.status, e.msg) }

// notFound: the engine has no such container, image or network.
func notFound(err error) bool {
	e, ok := err.(*engineError)
	return ok && e.status == 404
}

// spec is the part of a container's configuration the runner sets (the engine's ContainerConfig and HostConfig).
type spec struct {
	Image        string            `json:"Image"`
	Cmd          []string          `json:"Cmd"`
	Env          []string          `json:"Env"`
	WorkingDir   string            `json:"WorkingDir"`
	User         string            `json:"User"`
	Tty          bool              `json:"Tty"`
	Labels       map[string]string `json:"Labels"`
	HostConfig   hostConfig        `json:"HostConfig"`
	Networking   *networking       `json:"NetworkingConfig,omitempty"`
	StopTimeout  int               `json:"StopTimeout,omitempty"`
	ExposedPorts map[string]any    `json:"ExposedPorts,omitempty"`
}

type hostConfig struct {
	Binds          []string          `json:"Binds"`
	Memory         int64             `json:"Memory"`
	MemorySwap     int64             `json:"MemorySwap"`
	NanoCPUs       int64             `json:"NanoCpus"`
	PidsLimit      int64             `json:"PidsLimit"`
	CapDrop        []string          `json:"CapDrop"`
	SecurityOpt    []string          `json:"SecurityOpt"`
	NetworkMode    string            `json:"NetworkMode"`
	RestartPolicy  restartPolicy     `json:"RestartPolicy"`
	LogConfig      logConfig         `json:"LogConfig"`
	Tmpfs          map[string]string `json:"Tmpfs,omitempty"`
	Init           bool              `json:"Init"`
	ReadonlyRootfs bool              `json:"ReadonlyRootfs"`
}

type restartPolicy struct {
	Name              string `json:"Name"`
	MaximumRetryCount int    `json:"MaximumRetryCount,omitempty"`
}

type logConfig struct {
	Type   string            `json:"Type"`
	Config map[string]string `json:"Config"`
}

type networking struct {
	EndpointsConfig map[string]endpoint `json:"EndpointsConfig"`
}

type endpoint struct {
	Aliases []string `json:"Aliases,omitempty"`
}

// create makes a container named name; one left over by that name (a crash, an old run) is removed first.
func (d *docker) create(ctx context.Context, name string, s spec) (string, error) {
	_ = d.remove(ctx, name)
	var out struct{ Id string }
	err := d.call(ctx, "POST", "/containers/create?name="+url.QueryEscape(name), s, &out)
	if notFound(err) {
		// The image is not on this machine yet: pull it once, then make the container.
		if err = d.pull(ctx, s.Image); err == nil {
			err = d.call(ctx, "POST", "/containers/create?name="+url.QueryEscape(name), s, &out)
		}
	}
	return out.Id, err
}

// pull downloads an image, reading the engine's progress stream to its end (an error comes as its last line).
func (d *docker) pull(ctx context.Context, image string) error {
	repo, tag, found := strings.Cut(image, ":")
	if !found || strings.Contains(tag, "/") {
		repo, tag = image, "latest"
	}
	req, err := http.NewRequestWithContext(ctx, "POST", d.base+"/images/create?fromImage="+url.QueryEscape(repo)+"&tag="+url.QueryEscape(tag), nil)
	if err != nil {
		return err
	}
	res, err := d.http.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode >= 400 {
		raw, _ := io.ReadAll(io.LimitReader(res.Body, 4096))
		return &engineError{status: res.StatusCode, msg: strings.TrimSpace(string(raw))}
	}
	sc := bufio.NewScanner(res.Body)
	for sc.Scan() {
		var line struct{ Error string }
		if json.Unmarshal(sc.Bytes(), &line) == nil && line.Error != "" {
			return fmt.Errorf("pulling %s: %s", image, line.Error)
		}
	}
	return sc.Err()
}

func (d *docker) start(ctx context.Context, id string) error {
	return d.call(ctx, "POST", "/containers/"+url.PathEscape(id)+"/start", nil, nil)
}

// wait blocks until the container stops and answers its exit code.
func (d *docker) wait(ctx context.Context, id string) (int, error) {
	var out struct{ StatusCode int }
	err := d.call(ctx, "POST", "/containers/"+url.PathEscape(id)+"/wait", nil, &out)
	return out.StatusCode, err
}

func (d *docker) kill(ctx context.Context, id string) error {
	return d.call(ctx, "POST", "/containers/"+url.PathEscape(id)+"/kill", nil, nil)
}

// stop asks the container to end (SIGTERM), and kills it after the seconds given.
func (d *docker) stop(ctx context.Context, id string, seconds int) error {
	err := d.call(ctx, "POST", fmt.Sprintf("/containers/%s/stop?t=%d", url.PathEscape(id), seconds), nil, nil)
	if e, ok := err.(*engineError); ok && e.status == 304 {
		return nil // already stopped
	}
	return err
}

// remove deletes a container, running or not; one that is not there is no error.
func (d *docker) remove(ctx context.Context, id string) error {
	err := d.call(ctx, "DELETE", "/containers/"+url.PathEscape(id)+"?force=1&v=1", nil, nil)
	if notFound(err) {
		return nil
	}
	return err
}

// state is what the engine says of a container now.
type state struct {
	Status     string    `json:"Status"` // created, running, paused, restarting, removing, exited, dead
	Running    bool      `json:"Running"`
	OOMKilled  bool      `json:"OOMKilled"`
	ExitCode   int       `json:"ExitCode"`
	Error      string    `json:"Error"`
	StartedAt  time.Time `json:"StartedAt"`
	FinishedAt time.Time `json:"FinishedAt"`
}

func (d *docker) inspect(ctx context.Context, id string) (state, int, error) {
	var out struct {
		State        state
		RestartCount int
	}
	err := d.call(ctx, "GET", "/containers/"+url.PathEscape(id)+"/json", nil, &out)
	return out.State, out.RestartCount, err
}

// logs streams a container's output (it runs with a TTY, so the stream is plain text); follow keeps it open until the
// container stops.
func (d *docker) logs(ctx context.Context, id string, follow bool, tail int) (io.ReadCloser, error) {
	q := url.Values{"stdout": {"1"}, "stderr": {"1"}, "timestamps": {"0"}}
	if follow {
		q.Set("follow", "1")
	}
	if tail > 0 {
		q.Set("tail", fmt.Sprint(tail))
	}
	req, err := http.NewRequestWithContext(ctx, "GET", d.base+"/containers/"+url.PathEscape(id)+"/logs?"+q.Encode(), nil)
	if err != nil {
		return nil, err
	}
	res, err := d.http.Do(req)
	if err != nil {
		return nil, err
	}
	if res.StatusCode >= 400 {
		raw, _ := io.ReadAll(io.LimitReader(res.Body, 4096))
		res.Body.Close()
		return nil, &engineError{status: res.StatusCode, msg: strings.TrimSpace(string(raw))}
	}
	return res.Body, nil
}

// network makes sure a bridge network exists. An internal one has no way out to the internet: sites run on it and reach
// only the runner (and through it AnnexOne's data), unless the site may go out (egress).
func (d *docker) network(ctx context.Context, name string, internal bool) error {
	if err := d.call(ctx, "GET", "/networks/"+url.PathEscape(name), nil, nil); err == nil {
		return nil
	} else if !notFound(err) {
		return err
	}
	return d.call(ctx, "POST", "/networks/create", map[string]any{"Name": name, "Driver": "bridge", "Internal": internal, "CheckDuplicate": true, "Labels": map[string]string{"annexone.cloud": "1"}}, nil)
}

// connect adds a container to one more network, with aliases other containers there reach it by.
func (d *docker) connect(ctx context.Context, network, container string, aliases ...string) error {
	err := d.call(ctx, "POST", "/networks/"+url.PathEscape(network)+"/connect", map[string]any{"Container": container, "EndpointConfig": map[string]any{"Aliases": aliases}}, nil)
	if e, ok := err.(*engineError); ok && e.status == 403 && strings.Contains(e.msg, "already") {
		return nil
	}
	return err
}
