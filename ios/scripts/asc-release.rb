#!/usr/bin/env ruby
# App Store Connect API calls that can run on Linux.
require 'base64'
require 'json'
require 'net/http'
require 'openssl'
require 'uri'

class AppStoreConnect
  HOST = 'api.appstoreconnect.apple.com'

  class RequestError < StandardError
    attr_reader :status

    def initialize(request, uri, response)
      @status = response.code.to_i
      errors = begin
        JSON.parse(response.body.to_s).fetch('errors', []).map { |error| error['code'] }.join(', ')
      rescue JSON::ParserError
        ''
      end
      super("App Store Connect #{request.method} #{uri.path}: HTTP #{status} #{errors}".rstrip)
    end
  end

  def initialize
    @key = OpenSSL::PKey.read(ENV.fetch('ASC_KEY_P8'))
    @key_id = ENV.fetch('ASC_KEY_ID')
    @issuer = ENV.fetch('ASC_ISSUER_ID')
  end

  def request(url, body = nil)
    uri = URI(url)
    uri = URI::HTTPS.build(host: HOST, path: uri.path, query: uri.query) if uri.relative?
    abort 'Unexpected App Store Connect URL' unless uri.is_a?(URI::HTTPS) && uri.host == HOST && uri.port == 443

    request = body ? Net::HTTP::Post.new(uri) : Net::HTTP::Get.new(uri)
    if body
      request['Content-Type'] = 'application/json'
      request.body = JSON.generate(body)
    end
    retries = 0
    begin
      request['Authorization'] = "Bearer #{token}"
      response = Net::HTTP.start(uri.host, uri.port, use_ssl: true, open_timeout: 15, read_timeout: 45) do |http|
        http.request(request)
      end
      raise RequestError.new(request, uri, response) unless response.is_a?(Net::HTTPSuccess)
    rescue RequestError, Net::OpenTimeout, Net::ReadTimeout, EOFError, Errno::ECONNRESET => error
      raise if body || retries == 2
      raise if error.is_a?(RequestError) && error.status != 429 && error.status < 500

      retries += 1
      sleep(2 * retries)
      retry
    end
    JSON.parse(response.body) if response.body && !response.body.empty?
  end

  def list(path, params = {})
    url = "#{path}?#{URI.encode_www_form(params.merge('limit' => '200'))}"
    while url
      page = request(url)
      page.fetch('data').each { |item| yield item }
      url = page.fetch('links', {})['next']
    end
  end

  private

  def encode(bytes)
    Base64.urlsafe_encode64(bytes, padding: false)
  end

  def token
    header = { alg: 'ES256', kid: @key_id, typ: 'JWT' }
    now = Time.now.to_i
    claims = { iss: @issuer, iat: now, exp: now + 600, aud: 'appstoreconnect-v1' }
    message = [header, claims].map { |part| encode(JSON.generate(part)) }.join('.')
    # JWT uses two fixed-width integers. OpenSSL emits an ASN.1 sequence.
    integers = OpenSSL::ASN1.decode(@key.sign('SHA256', message)).value
    signature = integers.map { |integer| integer.value.to_s(16).rjust(64, '0') }.join
    "#{message}.#{encode([signature].pack('H*'))}"
  end
end

APP_ID = '6840872328'

def internal_group(api)
  groups = []
  api.list('/v1/betaGroups', 'filter[app]' => APP_ID, 'filter[isInternalGroup]' => 'true',
                           'fields[betaGroups]' => 'name,isInternalGroup') do |group|
    attributes = group.fetch('attributes')
    groups << group.fetch('id') if attributes['name'] == 'Internal' && attributes['isInternalGroup']
  end
  abort 'Expected exactly one internal TestFlight group named Internal' unless groups.size == 1
  groups.first
end

def next_build(api, minimum)
  highest = 308 # Last known manual release, even if its record is gone.
  {
    "/v1/apps/#{APP_ID}/builds" => ['builds', 'version'],
    "/v1/apps/#{APP_ID}/buildUploads" => ['buildUploads', 'cfBundleVersion']
  }.each do |path, (resource, field)|
    api.list(path, "fields[#{resource}]" => field) do |build|
      number = build.fetch('attributes')[field]
      next if number.nil?
      abort 'Unexpected CFBundleVersion in App Store Connect' unless number.match?(/\A\d+(?:\.\d+){0,2}\z/)
      highest = [highest, number.split('.').first.to_i].max
    end
  end
  [highest + 1, minimum].max
end

def distribute(api, group, version, number)
  filters = { 'filter[app]' => APP_ID, 'filter[version]' => number,
              'filter[preReleaseVersion.version]' => version,
              'filter[preReleaseVersion.platform]' => 'IOS',
              'fields[builds]' => 'processingState,buildAudienceType' }
  deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + 35 * 60
  loop do
    api.list('/v1/builds', filters) do |build|
      attributes = build.fetch('attributes')
      state = attributes.fetch('processingState')
      abort "Apple rejected build #{version} (#{number}): #{state}" if %w[INVALID FAILED].include?(state)
      next unless state == 'VALID'
      abort 'Expected an internal-only TestFlight build' unless attributes['buildAudienceType'] == 'INTERNAL_ONLY'

      id = build.fetch('id')
      path = "/v1/betaGroups/#{group}/relationships/builds"
      api.list(path) { |member| return if member.fetch('id') == id }
      begin
        api.request(path, data: [{ type: 'builds', id: id }])
      rescue AppStoreConnect::RequestError => error
        # Apple can add the build automatically between our GET and POST.
        raise unless [409, 422].include?(error.status)

        sleep 5
        api.list(path) { |member| return if member.fetch('id') == id }
        raise
      end
      return
    end
    abort "Timed out waiting for Apple to process #{version} (#{number})" if
      Process.clock_gettime(Process::CLOCK_MONOTONIC) >= deadline
    sleep 30
  end
end

def main
  case ARGV.shift
  when 'next-build'
    minimum = Integer(ARGV.fetch(0), 10)
    api = AppStoreConnect.new
    internal_group(api) # Fail before paying for the Mac runner if the group is missing.
    number = next_build(api, minimum)
    abort 'Build number exceeds the CFBundleVersion limit' if number > 9999
    puts number
  when 'distribute'
    version, number = ARGV
    abort 'Expected a release version and build number' unless
      version&.match?(/\A\d+\.\d+\.\d+\z/) && number&.match?(/\A[1-9]\d{0,3}\z/)
    api = AppStoreConnect.new
    distribute(api, internal_group(api), version, number)
    puts "TestFlight Internal: #{version} (#{number})"
  else
    abort 'Usage: asc-release.rb next-build <minimum> | distribute <version> <build>'
  end
rescue AppStoreConnect::RequestError => error
  abort error.message
end

main
