// Writes a self-signed HTTPS certificate for the local network, so phone browsers allow the camera.
// Run from anywhere: go run scripts/dev-cert.go -cert cert.pem -key key.pem localhost 127.0.0.1 192.168.1.20
package main

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"flag"
	"log"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"time"
)

func main() {
	certPath := flag.String("cert", "cert.pem", "certificate file to write")
	keyPath := flag.String("key", "key.pem", "private key file to write")
	flag.Parse()
	if flag.NArg() == 0 {
		log.Fatal("list the host names and IP addresses the certificate should cover")
	}
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		log.Fatal(err)
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 128))
	if err != nil {
		log.Fatal(err)
	}
	cert := x509.Certificate{SerialNumber: serial, Subject: pkix.Name{CommonName: "AnnexPrime local network"}, NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().AddDate(1, 0, 0), KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth}, BasicConstraintsValid: true}
	for _, host := range flag.Args() {
		if ip := net.ParseIP(host); ip != nil {
			cert.IPAddresses = append(cert.IPAddresses, ip)
		} else {
			cert.DNSNames = append(cert.DNSNames, host)
		}
	}
	der, err := x509.CreateCertificate(rand.Reader, &cert, &cert, &key.PublicKey, key)
	if err != nil {
		log.Fatal(err)
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		log.Fatal(err)
	}
	for path, block := range map[string]*pem.Block{*certPath: {Type: "CERTIFICATE", Bytes: der}, *keyPath: {Type: "PRIVATE KEY", Bytes: keyDER}} {
		if err = os.MkdirAll(filepath.Dir(path), 0o700); err == nil {
			err = os.WriteFile(path, pem.EncodeToMemory(block), 0o600)
		}
		if err != nil {
			log.Fatal(err)
		}
	}
}
