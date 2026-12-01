#!/usr/bin/env ruby
# App Store Connect API calls that can run on Linux.
require 'base64'
require 'json'
require 'net/http'
require 'open3'
require 'openssl'
require 'time'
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
    encoded_key, @key_id, @issuer = ENV.values_at('NOTARY_KEY_P8', 'NOTARY_KEY_ID', 'NOTARY_ISSUER')
    abort 'Set NOTARY_KEY_P8, NOTARY_KEY_ID and NOTARY_ISSUER for the App Store Connect team key' if
      [encoded_key, @key_id, @issuer].any? { |value| value.to_s.strip.empty? }
    @key = OpenSSL::PKey.read(Base64.strict_decode64(encoded_key.delete(" \t\r\n")))
  rescue ArgumentError, OpenSSL::PKey::PKeyError
    abort 'NOTARY_KEY_P8 must contain a Base64-encoded App Store Connect .p8 file'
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
BUNDLE_ID = 'app.bshk.playwake'

def check_access(api)
  ids = []
  api.list('/v1/apps', 'filter[bundleId]' => BUNDLE_ID, 'fields[apps]' => 'bundleId') do |app|
    ids << app.fetch('id') if app.fetch('attributes')['bundleId'] == BUNDLE_ID
  end
  abort "The NOTARY_* key cannot see #{BUNDLE_ID} (app #{APP_ID}) in App Store Connect" unless ids == [APP_ID]
  puts "App Store Connect access confirmed for #{BUNDLE_ID} (#{APP_ID})"
rescue AppStoreConnect::RequestError => error
  abort "Could not verify NOTARY_* access to #{BUNDLE_ID}: #{error.message}"
end

def distribution_certificate
  p12, password = ENV.values_at('APPLE_DISTRIBUTION_P12_BASE64', 'APPLE_DISTRIBUTION_P12_PASSWORD')
  abort 'Set APPLE_DISTRIBUTION_P12_BASE64 and APPLE_DISTRIBUTION_P12_PASSWORD' if
    p12.to_s.empty? || password.to_s.empty?
  pem, _, status = Open3.capture3(
    'openssl', 'pkcs12', '-legacy', '-clcerts', '-nokeys',
    '-passin', 'env:APPLE_DISTRIBUTION_P12_PASSWORD',
    stdin_data: Base64.strict_decode64(p12.delete(" \t\r\n")), binmode: true
  )
  abort 'Could not open the Apple Distribution .p12 with its supplied password' unless status.success?
  certificate = OpenSSL::X509::Certificate.new(pem)
  abort 'The Apple Distribution certificate has expired or is not yet valid' unless
    (certificate.not_before..certificate.not_after).cover?(Time.now)
  certificate.to_der
rescue ArgumentError, OpenSSL::X509::CertificateError
  abort 'APPLE_DISTRIBUTION_P12_BASE64 must contain a Base64-encoded Apple Distribution .p12'
end

def matching_certificate_id(api, der)
  api.list('/v1/certificates', 'filter[certificateType]' => 'DISTRIBUTION,IOS_DISTRIBUTION',
                               'fields[certificates]' => 'certificateContent') do |certificate|
    content = certificate.fetch('attributes')['certificateContent']
    return certificate.fetch('id') if content && Base64.decode64(content) == der
  end
  abort 'The Apple Distribution certificate from the .p12 is not registered in the ASC team for this key'
end

def reusable_profile(api, bundle, certificate)
  api.list("/v1/bundleIds/#{bundle}/profiles", 'fields[profiles]' => 'profileType,profileState,expirationDate,profileContent') do |profile|
    attrs = profile.fetch('attributes')
    next unless attrs['profileType'] == 'IOS_APP_STORE' && attrs['profileState'] == 'ACTIVE'
    next unless attrs['profileContent'] && Time.iso8601(attrs.fetch('expirationDate')) > Time.now

    api.list("/v1/profiles/#{profile.fetch('id')}/relationships/certificates") do |member|
      return attrs.fetch('profileContent') if member.fetch('id') == certificate
    end
  end
  nil
end

def app_store_profile(api, der)
  bundles = []
  api.list('/v1/bundleIds', 'filter[identifier]' => BUNDLE_ID, 'fields[bundleIds]' => 'identifier') do |bundle|
    bundles << bundle.fetch('id') if bundle.fetch('attributes')['identifier'] == BUNDLE_ID
  end
  abort "Expected one registered bundle ID for #{BUNDLE_ID}" unless bundles.size == 1
  bundle = bundles.first
  certificate = matching_certificate_id(api, der)
  existing = reusable_profile(api, bundle, certificate)
  return existing if existing

  name = "Playwake App Store CI #{Time.now.utc.strftime('%Y%m%d%H%M%S')}"
  response = api.request('/v1/profiles', data: {
    type: 'profiles',
    attributes: { name: name, profileType: 'IOS_APP_STORE' },
    relationships: {
      bundleId: { data: { type: 'bundleIds', id: bundle } },
      certificates: { data: [{ type: 'certificates', id: certificate }] }
    }
  })
  response.fetch('data').fetch('attributes').fetch('profileContent')
rescue AppStoreConnect::RequestError => error
  abort "Could not get the App Store profile for #{BUNDLE_ID}. Check NOTARY_* permissions for Certificates, Identifiers & Profiles: #{error.message}"
end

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
  last_error = nil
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
        # A VALID build can still be unavailable to TestFlight groups while
        # Apple finishes processing it. Recheck membership before retrying.
        raise unless [409, 422].include?(error.status)

        last_error = error.message
        break
      end
      return
    end
    if Process.clock_gettime(Process::CLOCK_MONOTONIC) >= deadline
      reason = last_error ? " (last response: #{last_error})" : ''
      abort "Timed out waiting for TestFlight Internal to accept #{version} (#{number})#{reason}"
    end
    sleep 30
  end
end

def main
  case ARGV.shift
  when 'check-access'
    check_access(AppStoreConnect.new)
  when 'profile'
    content = app_store_profile(AppStoreConnect.new, distribution_certificate)
    encoded = content.to_s.delete(" \t\r\n")
    abort 'ASC did not return a Base64-encoded App Store profile' unless
      encoded.match?(/\A[A-Za-z0-9+\/]+={0,2}\z/) && (encoded.size % 4).zero?
    puts encoded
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
    abort 'Usage: asc-release.rb check-access | profile | next-build <minimum> | distribute <version> <build>'
  end
rescue AppStoreConnect::RequestError => error
  abort error.message
end

main
