#!/bin/bash

# Test script for neet P2P calling via Nostr

set -e

# Alice and Bob's credentials
ALICE_NSEC="nsec16hrq5td8jze4748gkg99d0r5cj45tw9mh82rva27lrjunk5s9zdqjak0rw"
ALICE_NPUB="npub1tn7f3jt4j5vmax4ychts9hafe4h3rtz72u6qapttyw5h2jdf59pskz05hr"

BOB_NSEC="nsec13pqh2swmx9yvaxfzc3gt90txj8xe68enyeuew2mgfycys2wex4mqultanq"
BOB_NPUB="npub173gqj4wtk9naaqjhsxd4qa76murvgm72q5ya2zl"

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

echo -e "${BLUE}=== NEET P2P Calling Test via Nostr ===${NC}"
echo ""
echo -e "${BLUE}Alice:${NC}"
echo "  nsec: $ALICE_NSEC"
echo "  npub: $ALICE_NPUB"
echo ""
echo -e "${BLUE}Bob:${NC}"
echo "  nsec: $BOB_NSEC"  
echo "  npub: $BOB_NPUB"
echo ""

# Check if neet-cli exists
if [ ! -f "./target/debug/neet-cli" ]; then
    echo -e "${RED}Error: neet-cli binary not found. Run 'cargo build --bin neet-cli --no-default-features' first${NC}"
    exit 1
fi

echo -e "${GREEN}Step 1: Starting Alice (listener)${NC}"
echo "Alice will publish her contact info and listen for calls..."
echo ""

# Start Alice in background
./target/debug/neet-cli --disable-processing listen-flow --nsec "$ALICE_NSEC" --auto-accept > alice.log 2>&1 &
ALICE_PID=$!

echo "Alice started (PID: $ALICE_PID)"
echo "Waiting 10 seconds for Alice to publish and start listening..."
sleep 10

# Check if Alice is still running
if ! kill -0 $ALICE_PID 2>/dev/null; then
    echo -e "${RED}Alice failed to start. Check alice.log:${NC}"
    cat alice.log
    exit 1
fi

echo -e "${GREEN}Step 2: Bob calling Alice${NC}"
echo "Bob will lookup Alice's npub and call her..."
echo ""

# Bob calls Alice
echo "Bob calling Alice at $ALICE_NPUB"
./target/debug/neet-cli --disable-processing call-flow --nsec "$BOB_NSEC" "$ALICE_NPUB" || {
    echo -e "${RED}Bob's call failed. Checking Alice's log:${NC}"
    kill $ALICE_PID 2>/dev/null || true
    echo ""
    echo -e "${BLUE}Alice's log:${NC}"
    cat alice.log
    exit 1
}

echo -e "${GREEN}Call completed successfully!${NC}"

# Clean up
echo ""
echo "Cleaning up..."
kill $ALICE_PID 2>/dev/null || true
wait $ALICE_PID 2>/dev/null || true

echo -e "${GREEN}Test completed!${NC}"
echo ""
echo -e "${BLUE}Alice's log saved to: alice.log${NC}"