# usage: rb_store.rb <mode> <path> [n]   (PStore, Ruby's bundled transactional file store)
require "pstore"
mode, path = ARGV[0], ARGV[1]
s = PStore.new(path)
case mode
when "ack"
  i = 0
  loop { i += 1; s.transaction { s[:n] = i }; STDOUT.puts i; STDOUT.flush }
when "read"
  s.transaction(true) { puts s[:n].inspect }
when "incr"         # read in one transaction, write in another
  ARGV[2].to_i.times { v = s.transaction(true) { s[:n] } || 0; s.transaction { s[:n] = v + 1 } }
when "incr_atomic"  # one transaction around read and write
  ARGV[2].to_i.times { s.transaction { s[:n] = (s[:n] || 0) + 1 } }
end
